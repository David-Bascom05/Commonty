//! A record two devices changed, joined choice by choice: a star given on the
//! phone and a rating given on the computer are both kept, though the record
//! has one time. Both are held against the copy they were made from
//! (merged.rs); where both chose differently, or that copy is not known, the
//! record's own rule says (the later).
//!
//! What is made of both is said a second later than either, so whoever joins
//! by the time alone (an older version) takes it whole.
use serde_json::{Map, Value};

// said of the whole: what one device took away and another changed is not
// taken apart
const GONE: &[&str] = &["removed", "deleted"];

const TIME: &[&str] = &["at", "changed"];

fn is(o: &Map<String, Value>, key: &str) -> bool {
    o.get(key) == Some(&Value::Bool(true))
}

/// `a` and `b`, made from `base`, with `both` what the record's own rule makes
/// of them. The fields of one group of `together` are one choice
pub fn joined(base: Option<&Value>, a: &Value, b: &Value, both: &Value, together: &[&[&str]]) -> Value {
    if a == b || base == Some(b) {
        return a.clone();
    }
    if base == Some(a) {
        return b.clone();
    }
    let (Some(Value::Object(base)), Value::Object(a), Value::Object(b), Value::Object(both)) = (base, a, b, both) else { return both.clone() };
    if GONE.iter().any(|k| is(a, k) != is(b, k)) {
        return Value::Object(both.clone());
    }
    let mut out = Map::new();
    for key in both.keys().chain(a.keys()).chain(b.keys()) {
        if out.contains_key(key) {
            continue;
        }
        let of = |o: &Map<String, Value>| o.get(key).cloned().unwrap_or(Value::Null);
        let group = together.iter().find(|g| g.contains(&key.as_str()));
        let same = |x: &Map<String, Value>, y: &Map<String, Value>| group.is_some_and(|g| g.iter().all(|k| x.get(*k) == y.get(*k)));
        let v = match group {
            Some(_) if same(base, a) => of(b),
            Some(_) if same(base, b) => of(a),
            Some(_) => of(both),
            None => joined(Some(&of(base)), &of(a), &of(b), &of(both), together),
        };
        if !v.is_null() {
            out.insert(key.clone(), v);
        }
    }
    if out != *a && out != *b {
        for t in TIME {
            if let Some(at) = a.get(*t).and_then(Value::as_i64).max(b.get(*t).and_then(Value::as_i64)) {
                out.insert(t.to_string(), at.saturating_add(1).into());
            }
        }
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::joined;
    use serde_json::json;

    #[test]
    fn each_choice_is_the_side_s_that_made_it() {
        let base = json!({ "on": true, "pin": { "model": "a", "by": "x" }, "at": 1 });
        let a = json!({ "on": false, "pin": { "model": "b", "by": "x" }, "at": 5 });
        let b = json!({ "on": true, "pin": { "model": "a", "by": "y" }, "name": "n", "at": 6 });
        let of = |together: &[&[&str]]| {
            let made = joined(Some(&base), &a, &b, &b, together);
            assert_eq!(made, joined(Some(&base), &b, &a, &b, together), "the other way round");
            made
        };
        assert_eq!(of(&[]), json!({ "on": false, "pin": { "model": "b", "by": "y" }, "name": "n", "at": 7 }));
        assert_eq!(of(&[&["pin"]]), json!({ "on": false, "pin": { "model": "a", "by": "y" }, "name": "n", "at": 7 }));
        // one side alone changed it, or what both came from is not known
        assert_eq!(joined(Some(&base), &a, &base, &a, &[]), a);
        assert_eq!(joined(None, &a, &b, &b, &[]), b);
        // taken away on one side, changed on the other: the rule's word on the whole
        let gone = json!({ "on": true, "removed": true, "at": 5 });
        assert_eq!(joined(Some(&base), &gone, &b, &b, &[]), b);
        assert_eq!(joined(Some(&base), &gone, &b, &gone, &[]), gone);
    }
}
