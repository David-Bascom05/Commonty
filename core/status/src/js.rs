//! `app/web/status/types.js`, written from these types: what the pages know of a service is this, and nothing else

use crate::*;
use serde::Serialize;
use serde_json::{json, Value};

fn tag<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("a unit variant")
}

fn one<K: Kinds>() -> (String, Value) {
    let ops: serde_json::Map<String, Value> = K::OPS
        .iter()
        .map(|op| {
            let (noun, plural) = K::noun(*op);
            (tag(op).as_str().unwrap_or_default().to_string(), json!([noun, if plural { "are" } else { "is" }]))
        })
        .collect();
    let errors: serde_json::Map<String, Value> = K::OWN
        .iter()
        .map(|own| {
            let (level, ops) = K::meaning(*own);
            let level = tag(&State::from(level));
            (tag(own).as_str().unwrap_or_default().to_string(), json!({ "state": level, "ops": ops.iter().map(tag).collect::<Vec<_>>() }))
        })
        .collect();
    let key = tag(&K::SERVICE).as_str().unwrap_or_default().to_string();
    (key, json!({ "name": K::SERVICE.name(), "group": tag(&K::SERVICE.group()), "ops": ops, "errors": errors }))
}

pub fn js() -> String {
    let services: serde_json::Map<String, Value> = Service::ALL.iter().map(|s| with_service!(*s, K => one::<K>())).collect();
    let order: Vec<Value> = Service::ALL.iter().map(tag).collect();
    let all = json!({ "ORDER": order, "SERVICES": services });
    let mut out = String::from("// Generated from core/status (cargo test -p commonty-status); not edited by hand\n");
    for key in ["ORDER", "SERVICES"] {
        out.push_str(&format!("export const {key} = {};\n", serde_json::to_string(&all[key]).expect("json")));
    }
    out
}
