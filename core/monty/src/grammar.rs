//! The grammar (GBNF) of one message's decision, built from that message's
//! registry digest and code table (monty.md, The grammar). It can only write
//! places, routines, actions and items that exist in this message's lists.
//! Fixed key order, no optional whitespace.

use crate::codes::CodeTable;
use crate::types::{Param, ParamType, Registry};
use std::fmt::Write;

#[derive(Clone, Debug)]
pub struct GrammarOpts {
    /// `ctl` is present only while a routine is paused
    pub routine_paused: bool,
    /// services a `hand` may name (already filtered by the member's rules)
    pub tools: Vec<String>,
    pub max_bytes: usize,
    pub say_max: usize,
    pub hand_max: usize,
}

impl Default for GrammarOpts {
    fn default() -> Self {
        GrammarOpts { routine_paused: false, tools: vec![], max_bytes: 64 * 1024, say_max: 600, hand_max: 400 }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum GrammarError {
    TooLarge { bytes: usize, max: usize },
}

/// A GBNF literal for exactly `s`.
fn lit(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// A JSON string value for `s` as a GBNF literal.
fn json_lit(s: &str) -> String {
    lit(&serde_json::to_string(s).expect("string"))
}

fn alts(items: &[String]) -> String {
    items.join(" | ")
}

fn value_rule(p: &Param, codes: &CodeTable) -> Option<String> {
    match &p.ty {
        ParamType::Enum(vs) if !vs.is_empty() => {
            Some(format!("( {} )", alts(&vs.iter().map(|v| json_lit(v)).collect::<Vec<_>>())))
        }
        ParamType::Enum(_) => None,
        ParamType::Item(kind) => {
            let cs: Vec<String> = codes
                .item_order
                .iter()
                .filter(|(c, _)| codes.items[c].kind == *kind)
                .map(|(c, _)| json_lit(c))
                .collect();
            if cs.is_empty() { None } else { Some(format!("( {} )", alts(&cs))) }
        }
        ParamType::Text(n) => Some(format!("text{}", (*n).max(1))),
        ParamType::Int(..) => Some("int".to_string()),
        ParamType::Bool => Some("( \"true\" | \"false\" )".to_string()),
    }
}

/// `{"name":value,"name2":value}` for the params, or None if one cannot be
/// satisfied (an item param with no item of that kind in this message).
fn args_rule(params: &[Param], codes: &CodeTable) -> Option<String> {
    let mut parts = vec![];
    for p in params {
        let v = value_rule(p, codes)?;
        parts.push(format!("{} {v}", lit(&format!("\"{}\":", p.name))));
    }
    let body = parts.join(&format!(" {} ", lit(",")));
    Some(if body.is_empty() { lit("{}").to_string() } else { format!("{} {body} {}", lit("{"), lit("}")) })
}

pub fn build(reg: &Registry, codes: &CodeTable, o: &GrammarOpts) -> Result<String, GrammarError> {
    let mut g = String::new();
    let mut kinds: Vec<&str> = vec!["say", "go", "hand"];
    let mut texts: Vec<usize> = vec![o.say_max, o.hand_max];

    // places and items
    let places: Vec<String> = codes.place_order.iter().map(|(c, _)| json_lit(c)).collect();
    let items: Vec<String> = codes.item_order.iter().map(|(c, _)| json_lit(c)).collect();
    let mut rules = String::new();
    if places.is_empty() {
        kinds.retain(|k| *k != "go");
    } else {
        let _ = writeln!(rules, "place ::= {}", alts(&places));
        if items.is_empty() {
            let _ = writeln!(rules, "item ::= \"\\\"none\\\"\"");
        } else {
            let _ = writeln!(rules, "item ::= {}", alts(&items));
        }
        let _ = writeln!(
            rules,
            "go ::= {} place ( {} item )? ( {} goalt )? {}",
            lit("{\"k\":\"go\",\"p\":"),
            lit(",\"i\":"),
            lit(",\"alt\":"),
            lit("}")
        );
        let _ = writeln!(rules, "goalt ::= {} place ( {} item )? {}", lit("{\"p\":"), lit(",\"i\":"), lit("}"));
    }

    // routines
    let mut run_alts = vec![];
    for (c, i) in &codes.routine_order {
        let r = &reg.routines[*i];
        let head = lit(&format!("{{\"k\":\"run\",\"r\":\"{c}\""));
        if r.params.is_empty() {
            run_alts.push(format!("{head} {}", lit("}")));
        } else if let Some(a) = args_rule(&r.params, codes) {
            run_alts.push(format!("{head} {} {a} {}", lit(",\"a\":"), lit("}")));
        }
    }
    if !run_alts.is_empty() {
        let _ = writeln!(rules, "run ::= {}", alts(&run_alts));
        kinds.push("run");
    }

    // actions
    let mut do_alts = vec![];
    let mut do_inner = vec![];
    for (c, i) in &codes.action_order {
        let a = &reg.actions[*i];
        let Some(args) = args_rule(&a.params, codes) else { continue };
        do_alts.push(format!("{} {args} ( {} doalt )? {}", lit(&format!("{{\"k\":\"do\",\"a\":\"{c}\",\"x\":")), lit(",\"alt\":"), lit("}")));
        do_inner.push(format!("{} {args} {}", lit(&format!("{{\"a\":\"{c}\",\"x\":")), lit("}")));
        for p in &a.params {
            if let ParamType::Text(n) = p.ty {
                texts.push(n);
            }
        }
    }
    if !do_alts.is_empty() {
        let _ = writeln!(rules, "do ::= {}", alts(&do_alts));
        let _ = writeln!(rules, "doalt ::= {}", alts(&do_inner));
        kinds.push("do");
    }

    // hand
    let tools: Vec<String> = o.tools.iter().map(|t| json_lit(t)).collect();
    let toolset = if tools.is_empty() {
        lit("[]")
    } else {
        format!("{} ( tool ( {} tool )* )? {}", lit("["), lit(","), lit("]"))
    };
    if !tools.is_empty() {
        let _ = writeln!(rules, "tool ::= {}", alts(&tools));
    }
    let _ = writeln!(
        rules,
        "hand ::= {} text{} {} ( {} | {} ) {} {toolset} {}",
        lit("{\"k\":\"hand\",\"n\":"),
        o.hand_max,
        lit(",\"z\":"),
        lit("\"mid\""),
        lit("\"big\""),
        lit(",\"tools\":"),
        lit("}")
    );
    let _ = writeln!(
        rules,
        "say ::= {} text{} {}",
        lit("{\"k\":\"say\",\"t\":"),
        o.say_max,
        lit("}")
    );
    if o.routine_paused {
        let _ = writeln!(
            rules,
            "ctl ::= {} ( {} ) {}",
            lit("{\"k\":\"ctl\",\"c\":"),
            alts(&["continue", "stop", "skip", "back"].iter().map(|c| json_lit(c)).collect::<Vec<_>>()),
            lit("}")
        );
        kinds.push("ctl");
    }

    let _ = writeln!(g, "root ::= {}", alts(&kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>()));
    g.push_str(&rules);
    texts.sort_unstable();
    texts.dedup();
    for n in texts {
        // a long repeat is more rules than the engine takes: its length is held to when it is read
        let most = if n > 200 { "*".to_string() } else { format!("{{0,{n}}}") };
        let _ = writeln!(g, "text{n} ::= \"\\\"\" char{most} \"\\\"\"");
    }
    g.push_str("char ::= [^\"\\\\\\x00-\\x1f] | \"\\\\\" [\"\\\\/n]\n");
    g.push_str("int ::= \"-\"? [0-9]{1,12}\n");

    if g.len() > o.max_bytes {
        return Err(GrammarError::TooLarge { bytes: g.len(), max: o.max_bytes });
    }
    Ok(g)
}
