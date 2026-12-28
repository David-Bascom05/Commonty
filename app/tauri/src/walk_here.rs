//! The walk's "Keep on this device": what is kept, and it is all here at once
use serde_json::{json, Value};
use std::sync::Mutex;

static KEPT: Mutex<Vec<Value>> = Mutex::new(Vec::new());

pub fn here(action: &Value) -> Result<Value, String> {
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let things = action["things"].as_array().cloned().unwrap_or_default();
    let is = |t: &Value, u: &Value| t["app"] == u["app"] && t["id"] == u["id"];
    match action["do"].as_str() {
        Some("list") => {}
        Some("size") => return Ok(json!({ "bytes": 7_300_000 * things.len(), "have": 0, "room": 90_000_000_000u64, "fits": true })),
        Some("keep") => for t in &things {
            if !kept.iter().any(|k| is(k, t)) {
                kept.push(json!({ "app": t["app"], "id": t["id"], "title": t["title"], "files": 2, "bytes": 7_300_000, "have": 7_300_000, "gone": false }));
            }
        },
        Some("letGo") => kept.retain(|k| !things.iter().any(|t| is(k, t))),
        _ => return Err("no such action".into()),
    }
    Ok(json!({ "things": *kept, "lately": 0, "waits": { "why": "nothing" }, "busy": false }))
}
