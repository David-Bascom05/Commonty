// The walk's computers, made up: david's dev running, an old one in Trash,
// and a new one that comes up a moment after it is made. Answered in the
// controller's words and shown as the app shows them (computers::shown)
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::Instant;

struct Made {
    c: Value,
    since: Instant,
}

static WORLD: Mutex<Vec<Made>> = Mutex::new(Vec::new());

fn seeded() -> std::sync::MutexGuard<'static, Vec<Made>> {
    let mut w = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    if w.is_empty() {
        let at = Instant::now();
        w.push(Made { c: json!({ "id": "0123456789abcdef", "name": "dev", "os": "nixos", "cpuMillis": 2000, "memory": 4u64 << 30, "running": true, "trashed": 0, "box": "home3" }), since: at });
        w.push(Made { c: json!({ "id": "1123456789abcdef", "name": "old", "os": "nixos", "cpuMillis": 1000, "memory": 2u64 << 30, "running": false, "trashed": 1_797_000_000, "box": "home3" }), since: at });
    }
    w
}

fn view(m: &Made) -> Value {
    let mut c = m.c.clone();
    // an order is with its box for a moment
    if c["pending"].is_string() && m.since.elapsed().as_millis() > 1500 {
        c["pending"] = Value::Null;
    }
    crate::computers::shown(&c, "david")
}

pub(crate) fn computers(action: &Value) -> Result<Value, String> {
    let mut w = seeded();
    let id = action["id"].as_str().unwrap_or("").to_string();
    match action["do"].as_str().unwrap_or("") {
        "list" => Ok(json!({ "computers": w.iter().map(view).collect::<Vec<_>>() })),
        "create" => {
            let a = crate::computers::ask(&format!("{:016x}", w.len() + 0xa0), "david", "ssh-ed25519 AAAA", action)?;
            if w.iter().any(|m| m.c["name"] == a["name"]) {
                return Err("you have a computer by that name already".into());
            }
            let c = json!({ "id": a["id"], "name": a["name"], "os": a["os"], "cpuMillis": a["cpuMillis"], "memory": a["memory"],
                "running": true, "trashed": 0, "box": "home3", "pending": "create" });
            w.push(Made { c, since: Instant::now() });
            Ok(view(w.last().unwrap()))
        }
        what @ ("start" | "stop" | "delete" | "restore" | "purge") => {
            let at = w.iter().position(|m| m.c["id"] == id.as_str()).ok_or("no computer of yours by that id")?;
            if what == "purge" {
                w.remove(at);
                return Ok(json!({ "id": id, "state": "gone" }));
            }
            let m = &mut w[at];
            m.since = Instant::now();
            m.c["pending"] = json!(what);
            m.c["running"] = json!(what == "start");
            m.c["trashed"] = json!(if what == "delete" { 1_797_000_000u64 } else { 0 });
            Ok(view(m))
        }
        other => Err(format!("{other:?}: not a computers action")),
    }
}
