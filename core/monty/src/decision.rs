//! Parsing the model's output and validating it again in Rust against this
//! message's registry and code table (monty.md, The decision; Threats 3).
//! The grammar makes bad output rare; this makes it harmless.

use crate::codes::CodeTable;
use crate::types::{ItemRef, Param, ParamType, Registry, FORBIDDEN_ACTION_PREFIXES};
use serde::{Deserialize, Serialize};
use serde_json::Value as J;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Value {
    Str(String),
    Int(i64),
    Bool(bool),
    Item(ItemRef),
}

pub type Args = Vec<(String, Value)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Size {
    Mid,
    Big,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ctl {
    Continue,
    Stop,
    Skip,
    Back,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub place: String,
    pub item: Option<ItemRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    Say { text: String },
    Go { target: Target, alt: Option<Target> },
    Run { routine: String, args: Option<Args> },
    Do { action: String, args: Args, alt: Option<(String, Args)> },
    Hand { task: String, size: Size, tools: Vec<String> },
    Ctl(Ctl),
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecisionError {
    NotJson,
    NotAnObject,
    UnknownKind,
    BadKeys(String),
    UnknownCode(String),
    TooLong(&'static str),
    BadArg(String),
    NotAllowed(&'static str),
}

pub struct ParseCtx<'a> {
    pub registry: &'a Registry,
    pub codes: &'a CodeTable,
    pub routine_paused: bool,
    /// services the member's rules leave open to a hand-off
    pub allowed_tools: &'a [String],
    pub say_max: usize,
    pub hand_max: usize,
}

fn keys_exactly(o: &serde_json::Map<String, J>, required: &[&str], optional: &[&str]) -> Result<(), DecisionError> {
    for r in required {
        if !o.contains_key(*r) {
            return Err(DecisionError::BadKeys(format!("missing {r}")));
        }
    }
    for k in o.keys() {
        if !required.contains(&k.as_str()) && !optional.contains(&k.as_str()) {
            return Err(DecisionError::BadKeys(format!("extra {k}")));
        }
    }
    Ok(())
}

fn str_of<'a>(o: &'a serde_json::Map<String, J>, k: &str) -> Result<&'a str, DecisionError> {
    o.get(k).and_then(|v| v.as_str()).ok_or_else(|| DecisionError::BadArg(format!("{k} not a string")))
}

fn text_ok(s: &str, max: usize, what: &'static str) -> Result<(), DecisionError> {
    if s.chars().count() > max {
        return Err(DecisionError::TooLong(what));
    }
    if s.chars().any(|c| c.is_control() && c != '\n') {
        return Err(DecisionError::BadArg("control character".into()));
    }
    Ok(())
}

fn place_of(c: &str, ctx: &ParseCtx) -> Result<String, DecisionError> {
    let id = ctx.codes.places.get(c).ok_or_else(|| DecisionError::UnknownCode(c.into()))?;
    ctx.registry.place(id).map(|p| p.id.clone()).ok_or_else(|| DecisionError::UnknownCode(c.into()))
}

fn item_of(c: &str, ctx: &ParseCtx) -> Result<ItemRef, DecisionError> {
    ctx.codes.items.get(c).cloned().ok_or_else(|| DecisionError::UnknownCode(c.into()))
}

fn target(o: &serde_json::Map<String, J>, ctx: &ParseCtx, with_k: bool) -> Result<Target, DecisionError> {
    let _ = with_k;
    let place = place_of(str_of(o, "p")?, ctx)?;
    let item = match o.get("i") {
        None => None,
        Some(v) => Some(item_of(v.as_str().ok_or_else(|| DecisionError::BadArg("i".into()))?, ctx)?),
    };
    Ok(Target { place, item })
}

fn args_of(params: &[Param], v: &J, ctx: &ParseCtx) -> Result<Args, DecisionError> {
    let o = v.as_object().ok_or_else(|| DecisionError::BadArg("args not an object".into()))?;
    let names: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
    keys_exactly(o, &names, &[])?;
    let mut out = vec![];
    for p in params {
        let v = &o[&p.name];
        let val = match &p.ty {
            ParamType::Enum(vs) => {
                let s = v.as_str().ok_or_else(|| DecisionError::BadArg(p.name.clone()))?;
                if !vs.iter().any(|x| x == s) {
                    return Err(DecisionError::BadArg(format!("{} not in set", p.name)));
                }
                Value::Str(s.into())
            }
            ParamType::Item(kind) => {
                let it = item_of(v.as_str().ok_or_else(|| DecisionError::BadArg(p.name.clone()))?, ctx)?;
                if it.kind != *kind {
                    return Err(DecisionError::BadArg(format!("{} wrong kind", p.name)));
                }
                Value::Item(it)
            }
            ParamType::Text(n) => {
                let s = v.as_str().ok_or_else(|| DecisionError::BadArg(p.name.clone()))?;
                text_ok(s, *n, "text param")?;
                Value::Str(s.into())
            }
            ParamType::Int(lo, hi) => {
                let n = v.as_i64().ok_or_else(|| DecisionError::BadArg(p.name.clone()))?;
                if n < *lo || n > *hi {
                    return Err(DecisionError::BadArg(format!("{} out of range", p.name)));
                }
                Value::Int(n)
            }
            ParamType::Bool => Value::Bool(v.as_bool().ok_or_else(|| DecisionError::BadArg(p.name.clone()))?),
        };
        out.push((p.name.clone(), val));
    }
    Ok(out)
}

fn action_of<'a>(c: &str, ctx: &'a ParseCtx) -> Result<&'a crate::types::Action, DecisionError> {
    let id = ctx.codes.actions.get(c).ok_or_else(|| DecisionError::UnknownCode(c.into()))?;
    let a = ctx.registry.action(id).ok_or_else(|| DecisionError::UnknownCode(c.into()))?;
    if FORBIDDEN_ACTION_PREFIXES.iter().any(|p| a.id.starts_with(p)) {
        return Err(DecisionError::NotAllowed("account action"));
    }
    Ok(a)
}

pub fn parse(text: &str, ctx: &ParseCtx) -> Result<Decision, DecisionError> {
    let v: J = serde_json::from_str(text.trim()).map_err(|_| DecisionError::NotJson)?;
    let o = v.as_object().ok_or(DecisionError::NotAnObject)?;
    match o.get("k").and_then(|k| k.as_str()).ok_or(DecisionError::UnknownKind)? {
        "say" => {
            keys_exactly(o, &["k", "t"], &[])?;
            let t = str_of(o, "t")?;
            text_ok(t, ctx.say_max, "say")?;
            Ok(Decision::Say { text: t.into() })
        }
        "go" => {
            keys_exactly(o, &["k", "p"], &["i", "alt"])?;
            let main = target(o, ctx, true)?;
            let alt = match o.get("alt") {
                None => None,
                Some(a) => {
                    let ao = a.as_object().ok_or(DecisionError::NotAnObject)?;
                    keys_exactly(ao, &["p"], &["i"])?;
                    Some(target(ao, ctx, false)?)
                }
            };
            Ok(Decision::Go { target: main, alt })
        }
        "run" => {
            keys_exactly(o, &["k", "r"], &["a"])?;
            let c = str_of(o, "r")?;
            let id = ctx.codes.routines.get(c).ok_or_else(|| DecisionError::UnknownCode(c.into()))?;
            let r = ctx.registry.routine(id).ok_or_else(|| DecisionError::UnknownCode(c.into()))?;
            let args = match (o.get("a"), r.params.is_empty()) {
                (None, true) => None,
                (Some(a), false) => Some(args_of(&r.params, a, ctx)?),
                _ => return Err(DecisionError::BadKeys("routine args".into())),
            };
            Ok(Decision::Run { routine: r.id.clone(), args })
        }
        "do" => {
            keys_exactly(o, &["k", "a", "x"], &["alt"])?;
            let a = action_of(str_of(o, "a")?, ctx)?;
            let args = args_of(&a.params, &o["x"], ctx)?;
            let alt = match o.get("alt") {
                None => None,
                Some(av) => {
                    let ao = av.as_object().ok_or(DecisionError::NotAnObject)?;
                    keys_exactly(ao, &["a", "x"], &[])?;
                    let a2 = action_of(str_of(ao, "a")?, ctx)?;
                    Some((a2.id.clone(), args_of(&a2.params, &ao["x"], ctx)?))
                }
            };
            Ok(Decision::Do { action: a.id.clone(), args, alt })
        }
        "hand" => {
            keys_exactly(o, &["k", "n", "z", "tools"], &[])?;
            let n = str_of(o, "n")?;
            text_ok(n, ctx.hand_max, "hand")?;
            let size = match str_of(o, "z")? {
                "mid" => Size::Mid,
                "big" => Size::Big,
                _ => return Err(DecisionError::BadArg("z".into())),
            };
            let mut tools = vec![];
            for t in o["tools"].as_array().ok_or_else(|| DecisionError::BadArg("tools".into()))? {
                let t = t.as_str().ok_or_else(|| DecisionError::BadArg("tool".into()))?;
                if !ctx.allowed_tools.iter().any(|a| a == t) {
                    return Err(DecisionError::NotAllowed("tool"));
                }
                if !tools.iter().any(|x| x == t) {
                    tools.push(t.to_string());
                }
            }
            Ok(Decision::Hand { task: n.into(), size, tools })
        }
        "ctl" => {
            keys_exactly(o, &["k", "c"], &[])?;
            if !ctx.routine_paused {
                return Err(DecisionError::NotAllowed("ctl without a paused routine"));
            }
            Ok(Decision::Ctl(match str_of(o, "c")? {
                "continue" => Ctl::Continue,
                "stop" => Ctl::Stop,
                "skip" => Ctl::Skip,
                "back" => Ctl::Back,
                _ => return Err(DecisionError::BadArg("c".into())),
            }))
        }
        _ => Err(DecisionError::UnknownKind),
    }
}
