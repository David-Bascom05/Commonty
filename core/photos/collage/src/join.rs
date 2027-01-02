//! What two devices or two people made of the same collage at once, as one:
//! what each changed is there, and where both changed the same thing, the
//! later change is. Nothing put in by either is lost; what one took away
//! while the other worked on it stays.
use crate::change::mend;
use crate::model::Collage;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Two sides made from `base`, either way round the same. None where a side
/// is no collage.
pub fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let read = |x: &[u8]| serde_json::from_slice::<Collage>(x).ok();
    let (ca, cb) = (read(a)?, read(b)?);
    let text = |x: &[u8]| serde_json::from_slice::<Value>(x).ok();
    let (ja, jb, was) = (text(a)?, text(b)?, base.and_then(text));
    let a_last = (ca.changed, ja.to_string()) >= (cb.changed, jb.to_string());
    let (last, other, first) = if a_last { (&ja, &jb, &ca) } else { (&jb, &ja, &cb) };
    let mut c = serde_json::from_value::<Collage>(merged(was.as_ref(), last, other)).ok().unwrap_or_else(|| first.clone());
    c.changed = ca.changed.max(cb.changed);
    let aspect = c.size.aspect();
    for p in &mut c.pages {
        // the words of a template the later side left
        let with = p.template.clone();
        p.pieces.retain(|x| x.by.is_none() || x.by == with);
        mend(p, aspect);
    }
    // two that do not go together at all: the later, whole
    if c.check().is_err() { c = first.clone(); }
    serde_json::to_vec(&c).ok()
}

fn ids(v: &[Value]) -> Option<Vec<&str>> {
    let all: Vec<&str> = v.iter().map(|x| x.get("id").and_then(Value::as_str)).collect::<Option<_>>()?;
    (all.iter().collect::<BTreeSet<_>>().len() == all.len()).then_some(all)
}

/// Two values made from `was`: fields by name, things with an `id` by that.
/// `last` counts where both changed the same.
pub fn merged(was: Option<&Value>, last: &Value, other: &Value) -> Value {
    if last == other || was == Some(other) { return last.clone(); }
    if was == Some(last) { return other.clone(); }
    match (last, other) {
        // (two of another kind have no fields in common)
        (Value::Object(x), Value::Object(y)) if x.get("kind") == y.get("kind") && x.get("do") == y.get("do") => {
            let old = was.and_then(Value::as_object);
            let mut out = Map::new();
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                let o = old.and_then(|o| o.get(k));
                let v = match (x.get(k), y.get(k)) {
                    (Some(a), Some(b)) => Some(merged(o, a, b)),
                    (Some(v), None) | (None, Some(v)) => kept(o, v),
                    (None, None) => None,
                };
                if let Some(v) = v { out.insert(k.clone(), v); }
            }
            Value::Object(out)
        }
        (Value::Array(x), Value::Array(y)) => {
            let (Some(xs), Some(ys)) = (ids(x), ids(y)) else { return last.clone() };
            let empty = Vec::new();
            let old = was.and_then(Value::as_array).unwrap_or(&empty);
            let of = |all: &'_ [Value], id: &str| all.iter().find(|v| v.get("id").and_then(Value::as_str) == Some(id)).cloned();
            let mut out: Vec<(&str, Value)> = Vec::new();
            for (id, v) in xs.iter().zip(x) {
                let o = of(old, id);
                let v = match of(y, id) { Some(w) => Some(merged(o.as_ref(), v, &w)), None => kept(o.as_ref(), v) };
                if let Some(v) = v { out.push((id, v)); }
            }
            // what only the other has, behind what it stood behind there
            for (i, (id, v)) in ys.iter().zip(y).enumerate() {
                if xs.contains(id) { continue; }
                let Some(v) = kept(of(old, id).as_ref(), v) else { continue };
                let at = ys[..i].iter().rev().find_map(|b| out.iter().position(|(o, _)| o == b)).map_or(0, |n| n + 1);
                out.insert(at, (id, v));
            }
            Value::Array(out.into_iter().map(|(_, v)| v).collect())
        }
        _ => last.clone(),
    }
}

// on one side only: new or changed there, it stays; else the other took it away
fn kept(was: Option<&Value>, v: &Value) -> Option<Value> { (was != Some(v)).then(|| v.clone()) }
