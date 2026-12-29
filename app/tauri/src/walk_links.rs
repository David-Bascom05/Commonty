//! The walk's links for people without Commonty (docs/design/links.md): made
//! up here, one of them there from the start.
use serde_json::{json, Value};
use std::sync::Mutex;

static LINKS: Mutex<Vec<Value>> = Mutex::new(Vec::new());

fn link(id: &str, app: &Value, from: &Value, state: &str) -> Value {
    let first = from[0].as_str().unwrap_or_default().trim_end_matches('/');
    let title = if app == "photos" { "Grandma 90" } else if app == "passwords" { "Bank" } else if app == "movies" { "Charade (1963)" } else { first.rsplit('/').next().unwrap_or_default() };
    json!({ "id": id, "app": app, "from": from, "title": title, "files": 3, "size": 20_400_000, "made": 1_797_000_000,
        "address": "https://links.example.org/#AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyAh", "until": 0, "password": null, "adds": true,
        "added": { "count": 4, "broken": 1, "folder": format!("Added by link/{}", first.rsplit('/').next().unwrap_or_default()), "full": false, "most": 20_000_000_000u64, "failed": null },
        "state": state, "opens": true, "holds": true, "sent": 3_000_000, "of": 20_400_000, "failed": null })
}

pub fn links(action: &Value) -> Result<Value, String> {
    let mut all = LINKS.lock().unwrap_or_else(|e| e.into_inner());
    if all.is_empty() {
        all.push(link("1", &json!("files"), &json!(["Lake house/"]), "ready"));
    }
    if action["do"] == "on" {
        return Ok(json!({ "on": true, "any": true }));
    }
    let mut made = Value::Null;
    match action["do"].as_str() {
        Some("make") => {
            // the walk's Cafe asks for the PIN each time (walk_passwords.rs)
            if action["from"][0] == "item/33333333-3333-4333-8333-333333333333" && action["pin"] != "123456" {
                return Err("wrong PIN".into());
            }
            let mut l = link("2", &action["app"], &action["from"], "sending");
            if action["opens"] == 1 {
                (l["times"], l["until"], l["adds"]) = (json!(1), action["until"].clone(), json!(false));
            }
            if action["app"] == "music" {
                l["leaves"] = json!("2 songs are from a shared library, so the link leaves them out");
            }
            all.insert(0, l);
            made = json!("2");
        }
        Some("set") => all.iter_mut().filter(|l| l["id"] == action["id"]).for_each(|l| {
            (l["until"], l["password"], l["adds"], l["state"]) = (action["until"].clone(), action["password"].clone(), action["adds"].clone(), json!("ready"));
        }),
        Some("end") => all.retain(|l| l["id"] != action["id"]),
        _ => {}
    }
    Ok(json!({ "links": *all, "made": made }))
}
