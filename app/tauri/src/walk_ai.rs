// The walk's AI, made up: one provider key, two chats, and answers that
// stream in word by word as a provider's would, with their provenance.
// Nothing leaves the machine
use crate::walk::APP;
use serde_json::{json, Value};
use std::sync::Mutex;
use tauri::Manager;

struct World {
    settings: Value,
    keys: Vec<Value>,
    apps: Vec<Value>,
    chats: Vec<Value>,
    records: Vec<(String, Value)>,
    port: Option<u16>,
    /// what a program's session asks, until the window answers
    asks: Vec<Value>,
}

static WORLD: Mutex<Option<World>> = Mutex::new(None);

fn hex(n: u64) -> String {
    format!("{n:032x}")
}

fn world() -> std::sync::MutexGuard<'static, Option<World>> {
    let mut w = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    if w.is_none() {
        let prov = json!({ "route": "provider", "name": "Anthropic", "proof": "own", "providerModel": "claude-opus-5-5", "tokens": { "prompt": 12, "output": 40 }, "units": 0, "used": [], "leftOut": [] });
        let c1 = hex(1);
        *w = Some(World {
            settings: json!({ "where": "anywhere", "services": { "mail": { "on": true, "devices": true, "boxes": true, "community": false, "providers": false } }, "at": 1 }),
            keys: vec![json!({ "id": hex(9), "provider": "anthropic", "providerName": "Anthropic", "name": "Anthropic", "last4": "x7Qa", "base": null, "added": 1_797_000_000 })],
            apps: vec![json!({ "id": hex(8), "name": "Editor", "limit": { "provider": hex(9) }, "made": 1_797_000_000, "lastUsed": 1_797_100_000, "lastProgram": "code" })],
            chats: vec![
                json!({ "id": c1, "title": "Kettle descaling", "folder": "", "at": 1_797_200_000, "pin": { "provider": hex(9), "model": "claude-opus-5-5" } }),
                json!({ "id": hex(2), "title": "Trip to Lisbon", "folder": "", "at": 1_797_100_000, "pin": { "provider": hex(9), "model": "claude-opus-5-5" } }),
            ],
            records: vec![
                (c1.clone(), json!({ "id": hex(3), "parent": null, "role": "user", "parts": [{ "type": "text", "text": "How do I descale a kettle?" }], "at": 1_797_200_000 })),
                (c1.clone(), json!({ "id": hex(4), "parent": hex(3), "role": "assistant", "parts": [{ "type": "text", "text": "Fill it halfway with equal parts water and white vinegar, boil, leave it an hour, then rinse twice." }], "provenance": prov, "at": 1_797_200_005 })),
            ],
            port: None,
            asks: vec![json!({ "session": "s1-1", "ask": "ask-1-1", "summary": "Edit {\"path\":\"notes.txt\"}" })],
        });
    }
    w
}

fn tell(detail: Value) {
    if let Some(w) = APP.get().and_then(|a| a.get_webview_window("main")) {
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-ai', {{ detail: {detail} }}));"));
    }
}

static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(100);

fn next() -> String {
    hex(NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
}

pub fn ai(action: &Value) -> Result<Value, String> {
    let mut g = world();
    let w = g.as_mut().unwrap();
    match action["do"].as_str() {
        Some("asks") => Ok(json!({ "asks": w.asks })),
        Some("answerAsk") => {
            w.asks.retain(|a| a["ask"] != action["ask"]);
            Ok(json!({ "ok": true }))
        }
        Some("state") => Ok(json!({
            "settings": w.settings, "keys": w.keys, "apps": w.apps,
            "providers": commonty_ai::provider::PROVIDERS.iter().map(|p| json!({ "id": p.id, "name": p.name, "custom": p.base.is_empty() })).collect::<Vec<_>>(),
            "services": commonty_ai::route::SERVICES,
            "library": commonty_ai::connectors::Library::builtin().listed().collect::<Vec<_>>(),
            "endpoint": { "offered": true, "port": w.port },
        })),
        Some("set") => {
            if let Some(x) = action.get("where") {
                w.settings["where"] = x.clone();
            }
            if let Some(s) = action["service"].as_str() {
                w.settings["services"][s] = action["routes"].clone();
            }
            Ok(json!({ "settings": w.settings }))
        }
        Some("chats") => Ok(json!({ "chats": w.chats })),
        Some("models") => Ok(json!({ "models": ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"] })),
        Some("addKey") => {
            let p = commonty_ai::provider::provider(action["provider"].as_str().unwrap_or("")).ok_or("not a provider")?;
            let k = json!({ "id": next(), "provider": p.id, "providerName": p.name, "name": p.name, "last4": "abcd", "base": action["base"], "added": 1_797_300_000 });
            w.keys.push(k.clone());
            Ok(json!({ "key": k, "models": ["model-a", "model-b"] }))
        }
        Some("removeKey") => {
            w.keys.retain(|k| k["id"] != action["id"]);
            Ok(json!({ "ok": true }))
        }
        Some("addApp") => {
            let a = json!({ "id": next(), "name": action["name"], "limit": action["limit"], "made": 1_797_300_000 });
            w.apps.push(a.clone());
            Ok(json!({ "app": a, "key": format!("ck-{}", "a".repeat(52)) }))
        }
        Some("revokeApp") => {
            w.apps.retain(|k| k["id"] != action["id"]);
            Ok(json!({ "ok": true }))
        }
        Some("endpoint") => {
            w.port = action["on"].as_bool().unwrap_or(false).then_some(41414);
            Ok(json!({ "port": w.port }))
        }
        Some("open") => {
            let id = action["chat"].as_str().unwrap_or("");
            let records: Vec<&Value> = w.records.iter().filter(|(c, _)| c == id).map(|(_, r)| r).collect();
            let leaf = records.last().and_then(|r| r["id"].as_str()).map(String::from);
            let meta = w.chats.iter().find(|c| c["id"] == id).cloned().unwrap_or(json!({}));
            Ok(json!({ "meta": meta, "records": records, "leaf": leaf }))
        }
        Some("rename") | Some("pin") => {
            let id = action["chat"].clone();
            let c = w.chats.iter_mut().find(|c| c["id"] == id).ok_or("no such chat")?;
            if let Some(t) = action["title"].as_str() {
                c["title"] = json!(t);
            }
            if action.get("pin").is_some() {
                c["pin"] = action["pin"].clone();
            }
            Ok(json!({ "meta": c }))
        }
        Some("delete") => {
            let id = action["chat"].clone();
            w.chats.retain(|c| c["id"] != id);
            w.records.retain(|(c, _)| json!(c) != id);
            Ok(json!({ "ok": true }))
        }
        Some("stop") | Some("voice") => Ok(json!({ "ok": true })),
        Some("send") => {
            let chat = action["chat"].as_str().map(String::from).unwrap_or_else(next);
            let q = if action["regenerate"] == true { action["parent"].as_str().unwrap_or("").to_string() } else { next() };
            if action["regenerate"] != true {
                w.records.push((chat.clone(), json!({ "id": q, "parent": action["parent"], "role": "user", "parts": [{ "type": "text", "text": action["text"] }], "at": 1_797_300_000 })));
            }
            let pin = action.get("pin").filter(|p| !p.is_null()).cloned().unwrap_or(json!({ "provider": hex(9), "model": "claude-opus-5-5" }));
            let meta = match w.chats.iter().find(|c| c["id"] == chat.as_str()) {
                Some(m) => m.clone(),
                None => {
                    let m = json!({ "id": chat, "title": action["text"].as_str().unwrap_or("New chat").chars().take(60).collect::<String>(), "folder": "", "at": 1_797_300_000, "pin": pin });
                    w.chats.insert(0, m.clone());
                    m
                }
            };
            let a = next();
            let (chat2, a2, q2) = (chat.clone(), a.clone(), q.clone());
            std::thread::spawn(move || {
                let text = "Here is a short answer, streamed a word at a time as a provider's would be.";
                let mut said = String::new();
                for word in text.split_inclusive(' ') {
                    std::thread::sleep(std::time::Duration::from_millis(30));
                    said.push_str(word);
                    tell(json!({ "chat": chat2, "id": a2, "text": word }));
                }
                let r = json!({ "id": a2, "parent": q2, "role": "assistant", "parts": [{ "type": "text", "text": said }],
                    "provenance": { "route": "provider", "name": "Anthropic", "proof": "own", "providerModel": "claude-opus-5-5", "tokens": { "prompt": 20, "output": 16 }, "units": 0, "used": [], "leftOut": [] }, "at": 1_797_300_001 });
                if let Some(w) = WORLD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    w.records.push((chat2.clone(), r.clone()));
                }
                tell(json!({ "chat": chat2, "id": a2, "done": r }));
            });
            Ok(json!({ "chat": chat, "question": q, "answer": a, "meta": meta }))
        }
        _ => Err("not an AI action".into()),
    }
}
