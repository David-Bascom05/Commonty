// The walk's AI, made up: off at first with nothing to answer, a
// provider key, a model for this device that "downloads", two chats, and answers that come word by
// word with their provenance. As the app does (app/ai): typed words are
// kept, locked or not, and an answer cut by a lock goes on after it.
// Nothing leaves the machine
use crate::walk::APP;
use serde_json::{json, Value};
use std::sync::Mutex;
use tauri::Manager;

/// What somebody wrote as Monty, in the walk
const WROTE: &str = "const kind = 'scene', name = 'A snail', reason = 'The <b>post</b> is late today.', seconds = 6;\nfunction draw(t) { const x = -100 + 12 * t; front.fillStyle = '#c98a5a'; front.beginPath(); front.arc(x, 20, 9, 0, 7); front.fill(); front.fillStyle = '#e8c9a0'; front.fillRect(x - 6, 27, 24, 5); face({ lookX: -4, lookY: 3, look: t > 4 ? 'happy' : 'wonder' }); }";

struct World {
    dropped: u8,
    stopped: u8,
    // what the system's speech service was asked to say, and to stop
    aloud: Vec<Value>,
    settings: Value,
    monty: Value,
    visited: Value,
    keys: Vec<Value>,
    apps: Vec<Value>,
    chats: Vec<Value>,
    /// each as its page has it: id, name, told, files
    projects: Vec<Value>,
    memory: Vec<Value>,
    wardrobe: commonty_ai::wardrobe::Wardrobe,
    records: Vec<(String, Value)>,
    port: Option<u16>,
    drafts: std::collections::BTreeMap<String, (String, u64)>,
    got: u64,
    getting: bool,
    /// ChatGPT: "", "waiting" for the browser, or "in"
    chatgpt: &'static str,
    /// the person's box: none yet, and what it has of its model
    here: Option<(u64, bool)>,
    /// whether the person turned AI on there
    box_on: bool,
    /// the answers being written: their chat and record
    writing: Vec<(String, Value)>,
}

const LARGE: u64 = 2_740_937_888;
const MODEL: u64 = 1_280_835_840;
/// a box's
const BOX: u64 = 12_109_566_624;

fn local(w: &World) -> Value {
    let m = |id: &str, name: &str, size: u64, got: u64, missing: u64| json!({ "id": id, "name": name, "licence": "Apache-2.0", "size": size, "got": got, "ready": got == size, "missing": missing });
    json!({ "offered": true, "looked": true, "gpu": null, "suits": "qwen3.5-2b",
        "models": [m("qwen3.5-4b", "Qwen3.5 4B", LARGE, 0, 1_500_000_000), m("qwen3.5-2b", "Qwen3.5 2B", MODEL, w.got, 0)],
        "getting": w.getting.then_some("qwen3.5-2b") })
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
            dropped: 0,
            stopped: 0,
            aloud: vec![],
            visited: Value::Null,
            monty: json!({ "pin": null, "known": true }),
            settings: json!({ "on": false, "where": "anywhere", "services": {}, "at": 1 }),
            keys: vec![],
            apps: vec![json!({ "id": hex(8), "name": "Editor", "limit": { "provider": hex(9) }, "made": 1_797_000_000, "lastUsed": 1_797_100_000, "lastProgram": "code" })],
            chats: vec![
                json!({ "id": c1, "title": "Kettle descaling", "folder": "", "at": 1_797_200_000, "pin": { "provider": hex(9), "model": "claude-opus-5-5" } }),
                json!({ "id": hex(2), "title": "Trip to Lisbon", "folder": "", "at": 1_797_100_000, "pin": { "provider": hex(9), "model": "claude-opus-5-5" } }),
            ],
            projects: vec![],
            memory: vec![],
            wardrobe: Default::default(),
            records: vec![
                (c1.clone(), json!({ "id": hex(3), "parent": null, "role": "user", "parts": [{ "type": "text", "text": "How do I descale a kettle?" }], "at": 1_797_200_000 })),
                (c1.clone(), json!({ "id": hex(4), "parent": hex(3), "role": "assistant", "parts": [{ "type": "text", "text": "Fill it halfway with equal parts water and white vinegar, boil, leave it an hour, then rinse twice." }], "provenance": prov, "at": 1_797_200_005 })),
            ],
            port: None,
            drafts: Default::default(),
            got: 0,
            getting: false,
            chatgpt: "",
            here: None,
            box_on: false,
            writing: vec![],
        });
    }
    w
}

fn tell(detail: Value) {
    if let Some(w) = APP.get().and_then(|a| a.get_webview_window("main")) {
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-ai', {{ detail: {detail} }}));"));
    }
}

static GO: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(100);

fn next() -> String {
    hex(NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
}

/// AI is on, and the person's box has its model
pub fn box_answers() -> bool {
    world().as_ref().is_some_and(|w| w.settings["on"] == true && w.box_on && w.here == Some((BOX, false)))
}

/// AI is on, and this device has its model
pub fn device_answers() -> bool {
    world().as_ref().is_some_and(|w| w.settings["on"] == true && w.got == MODEL)
}

/// The choice for Monty is there and cannot be read
pub fn monty_unread() -> bool {
    world().as_ref().is_some_and(|w| w.monty["known"] == false)
}

/// Who was chosen for Monty: the choice, and its key's name
pub fn montys() -> Option<(Value, String)> {
    let g = world();
    let w = g.as_ref()?;
    let pin = w.monty["pin"].clone();
    let name = w.keys.iter().find(|k| k["id"] == pin["provider"])?["name"].as_str()?.to_string();
    Some((pin, name))
}

pub fn ai(action: &Value) -> Result<Value, String> {
    let locked = !crate::walk::unlocked();
    let mut g = world();
    let w = g.as_mut().unwrap();
    // the next new chat: the one with words typed and no message yet, or a new one
    let draft = action["chat"].as_str().map(String::from).unwrap_or_else(|| {
        let mut typed = w.drafts.iter().filter(|(id, d)| !d.0.is_empty() && !w.chats.iter().any(|c| c["id"] == id.as_str()));
        typed.next().map_or_else(next, |(id, _)| id.clone())
    });
    if action["do"] == "draft" {
        let on = w.drafts.get(&draft).map(|d| d.1.to_string());
        if action["on"].as_str().map(String::from) != on {
            return Err("changed in another window".into());
        }
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        w.drafts.insert(draft, (action["text"].as_str().unwrap_or("").into(), n));
        return Ok(json!({ "on": n.to_string() }));
    }
    if locked {
        return Err("locked".into());
    }
    match action["do"].as_str() {
        Some("drafted") => Ok(w.drafts.get(&draft).map_or(json!({ "chat": draft, "text": "", "on": null }), |d| json!({ "chat": draft, "text": d.0, "on": d.1.to_string() }))),
        Some("get") => {
            w.getting = true;
            drop(g);
            std::thread::spawn(|| loop {
                std::thread::sleep(std::time::Duration::from_millis(100));
                let mut g = world();
                let w = g.as_mut().unwrap();
                // half of it, until it is paused and asked for again
                let most = if w.got >= MODEL / 2 { MODEL } else { MODEL / 2 };
                if !w.getting {
                    return;
                }
                w.got = (w.got + MODEL / 20).min(most);
                if w.got == MODEL {
                    w.getting = false;
                    drop(g);
                    tell(json!({ "local": true }));
                    return;
                }
                let d = json!({ "download": { "id": "qwen3.5-2b", "got": w.got, "size": MODEL } });
                let over = w.got == most;
                drop(g);
                tell(d);
                if over {
                    // it "hangs" here, as on a network that stopped
                    while WORLD.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|w| w.getting) {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    return;
                }
            });
            Ok(json!({ "ok": true }))
        }
        // the walk's own: a box is the person's from here on
        Some("walkBox") => {
            w.here = Some((0, false));
            drop(g);
            tell(json!({ "local": true }));
            Ok(json!({ "ok": true }))
        }
        // the walk's own: the provider that is waited for goes on, to thinking and then to being full
        Some("walkGo") => {
            GO.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(json!({ "ok": true }))
        }
        Some(what @ ("boxOn" | "boxOff")) => {
            w.box_on = what == "boxOn";
            Ok(json!({ "ok": true }))
        }
        // half of it at first, all of it once it is asked for again
        Some("boxGet") => {
            w.here = Some(if w.here.is_some_and(|h| h.0 > 0) { (BOX, false) } else { (BOX / 2, true) });
            Ok(json!({ "ok": true }))
        }
        Some("boxStop") => {
            w.here = w.here.map(|h| (h.0, false));
            Ok(json!({ "ok": true }))
        }
        Some("pause") => {
            w.getting = false;
            drop(g);
            tell(json!({ "local": true }));
            Ok(json!({ "ok": true }))
        }
        Some("removeModel") => {
            w.got = 0;
            Ok(json!({ "ok": true }))
        }
        Some("warm") => Ok(json!({ "ok": true })),
        // a computer whose own speech service has a voice (app/ai/src/aloud.rs)
        Some("voices") => Ok(json!({ "voices": [{ "name": "English (America)", "lang": "en-US", "module": "espeak-ng", "default": true }] })),
        Some("say" | "hush") => { w.aloud.push(action.clone()); Ok(json!({ "ok": true })) }
        Some("walkAloud") => Ok(json!(w.aloud)),
        // a quarter is read, and the rest a moment later; one that asks to be cancelled waits for that
        Some("read") => {
            let (chat, waits) = (action["chat"].clone(), action["text"].as_str().unwrap_or("").starts_with("Cancel"));
            std::thread::spawn(move || {
                tell(json!({ "reading": { "chat": chat, "far": 0.25 } }));
                if !waits {
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                    tell(json!({ "reading": { "chat": chat, "far": null } }));
                }
            });
            Ok(json!({ "ok": true }))
        }
        Some("readStop") => Ok(json!({ "ok": true })),
        Some("state") => Ok(json!({
            "memory": w.memory, "settings": w.settings, "monty": w.monty, "keys": w.keys, "apps": w.apps,
            "providers": commonty_ai::provider::PROVIDERS.iter().map(|p| json!({ "id": p.id, "name": p.name, "custom": p.base.is_empty(), "keysAt": p.keys_at, "levels": commonty_ai::provider::has_levels(p), "search": commonty_ai::search::has(p.id) })).collect::<Vec<_>>(),
            "endpoint": { "offered": true, "port": w.port },
            "chatgpt": { "signedIn": w.chatgpt == "in", "confirm": w.chatgpt == "came", "email": matches!(w.chatgpt, "in" | "came").then_some("ann@example.org"), "waiting": w.chatgpt == "waiting", "said": null, "unknown": (w.chatgpt == "odd").then(|| json!({ "line": "OpenAI refused the sign-in", "details": "Commonty, Continue with ChatGPT\nStep: code for tokens\nStatus: 400" })), "unconfirmed": w.chatgpt == "left", "removed": w.chatgpt == "left" },
            "local": local(w),
            "boxes": w.here.iter().map(|(got, getting)| json!({ "id": "7:home", "name": "home", "up": true, "on": w.box_on, "getting": getting, "error": null,
                "model": if !w.box_on { Value::Null } else { json!({ "id": "gpt-oss-20b", "name": "gpt-oss 20B", "licence": "Apache-2.0", "size": BOX, "got": got, "ready": *got == BOX }) } })).collect::<Vec<_>>(),
        })),
        Some("set") => {
            if let Some(on) = action.get("on") {
                w.settings["on"] = on.clone();
            }
            if let Some(x) = action.get("monty") {
                // (the walk's own: one that cannot be read)
                w.monty = json!({ "pin": if *x == "unread" { Value::Null } else { x.clone() }, "known": *x != "unread" });
            }
            if let Some(x) = action.get("where") {
                w.settings["where"] = x.clone();
            }
            if let Some(x) = action.get("things") {
                let mut s: commonty_ai::route::Settings = serde_json::from_value(w.settings.clone()).map_err(|e| e.to_string())?;
                commonty_app_ai::things::choose(&mut s, x)?;
                w.settings["services"] = json!(s.services);
            }
            Ok(json!({ "settings": w.settings, "monty": w.monty }))
        }
        Some("chats") => Ok(json!({ "chats": w.chats, "projects": w.projects.iter().map(|p| json!({ "id": p["id"], "name": p["name"] })).collect::<Vec<_>>() })),
        // the browser is the walk's: it comes back by itself, a moment after the second press
        Some("chatgptSignIn") => {
            w.chatgpt = "waiting";
            static PRESSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if PRESSED.swap(true, std::sync::atomic::Ordering::SeqCst) {
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    if let Some(w) = world().as_mut() {
                        w.chatgpt = "came";
                    }
                    tell(json!({ "local": true, "chatgpt": true }));
                });
            }
            Ok(json!({ "ok": true }))
        }
        Some("chatgptAccept") => {
            w.chatgpt = "in";
            Ok(json!({ "ok": true }))
        }
        // OpenAI "does not confirm" it, and a device with a sign-in was removed
        Some("chatgptSignOut") => {
            w.chatgpt = "left";
            Ok(json!({ "ok": true }))
        }
        // given up, it is as if OpenAI had answered something nobody knows
        Some("chatgptCancel") => {
            w.chatgpt = "odd";
            Ok(json!({ "ok": true }))
        }
        Some("openSource") => {
            w.visited = action["url"].clone();
            Ok(json!({ "ok": true }))
        }
        // (the walk's own)
        Some("walkVisited") => Ok(w.visited.clone()),
        Some("chatgptSeen") => {
            w.chatgpt = "";
            Ok(json!({ "ok": true }))
        }
        Some("models") if action["key"] == "chatgpt" => Ok(json!({ "models": ["gpt-x"], "named": { "gpt-x": "GPT X" } })),
        Some("models") => Ok(json!({ "models": ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"] })),
        Some("addKey") => {
            let p = commonty_ai::provider::provider(action["provider"].as_str().unwrap_or("")).ok_or("not a provider")?;
            // the first is the one the made-up chats were asked with
            let id = if w.keys.is_empty() { hex(9) } else { next() };
            let k = json!({ "id": id, "provider": p.id, "providerName": p.name, "name": action["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(p.name), "last4": "abcd", "base": action["base"], "added": 1_797_300_000 });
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
            let writing: Vec<&Value> = w.writing.iter().filter(|(c, _)| c == id).map(|(_, r)| r).collect();
            Ok(json!({ "meta": meta, "records": records, "leaf": leaf, "writing": writing }))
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
            if let Some(p) = action.get("project") {
                c["folder"] = p.clone();
            }
            Ok(json!({ "meta": c }))
        }
        Some("delete") => {
            let id = action["chat"].clone();
            w.chats.retain(|c| c["id"] != id);
            w.records.retain(|(c, _)| json!(c) != id);
            Ok(json!({ "ok": true }))
        }
        // Monty's wardrobe (app/ai/src/wardrobe.rs), with somebody who writes: what is not taken at first, then a scene
        Some(what) if what.starts_with("wardrobe") => {
            let id = action["id"].as_str().unwrap_or("").to_string();
            match what {
                "wardrobeOn" => w.wardrobe.on = action["on"] == true,
                "wardrobeWear" => w.wardrobe.wears = id,
                "wardrobeDrop" => w.wardrobe.throw_away(&id, 1),
                "wardrobeMake" => {
                    let bad = action["why"].is_null();
                    if bad { w.wardrobe.ask(next().as_str().unwrap_or("").into(), 1_797_300_000); }
                    return Ok(json!({ "code": if bad { "function draw() { fetch(1) }" } else { WROTE }, "mends": true }));
                }
                "wardrobeKeep" => w.wardrobe.things.push(commonty_ai::wardrobe::Thing { id: "5".repeat(32), code: WROTE.into(), name: action["name"].as_str().unwrap_or("").into(), reason: action["reason"].as_str().unwrap_or("").into(), worn: action["worn"] == true, at: 1 }),
                _ => {}
            }
            let v = &w.wardrobe;
            Ok(json!({ "on": v.on, "wears": v.wears, "things": v.things, "gone": v.gone.keys().collect::<Vec<_>>(), "full": v.full(), "left": v.left(1_797_300_000), "writes": true, "who": { "id": "provider x claude", "name": "Claude Opus 5.5" } }))
        }
        Some(what) if what.starts_with("memory") => {
            match what {
                "memoryAdd" => w.memory.insert(0, json!({ "id": next(), "text": action["text"], "shown": false, "here": true })),
                "memoryEdit" => w.memory.iter_mut().filter(|l| l["id"] == action["id"]).for_each(|l| l["text"] = action["text"].clone()),
                "memoryDelete" => w.memory.retain(|l| l["id"] != action["id"]),
                "memoryClear" => w.memory.clear(),
                _ => w.settings["services"]["memory"] = json!(commonty_app_ai::things::routes(&action["to"])?),
            }
            Ok(json!({ "memory": w.memory, "settings": w.settings }))
        }
        Some(what) if what.starts_with("project") => {
            if what == "projectSet" && action["id"].is_null() {
                w.projects.push(json!({ "id": next(), "name": action["name"], "told": "", "files": [] }));
                return Ok(w.projects.last().unwrap().clone());
            }
            let at = w.projects.iter().position(|p| p["id"] == action["id"]).ok_or("no such project")?;
            if what == "projectDelete" {
                return Ok(w.projects.remove(at));
            }
            let p = &mut w.projects[at];
            for k in ["name", "told"] {
                if let Some(v) = action.get(k).filter(|_| what == "projectSet") {
                    p[k] = v.clone();
                }
            }
            let files = p["files"].as_array_mut().ok_or("no files")?;
            match what {
                "projectFile" => {
                    let f = commonty_app_ai::files::read(action)?;
                    files.push(json!({ "id": next(), "name": f["name"], "chars": f["text"].as_str().unwrap_or("").len(), "cut": f["cut"] }));
                }
                "projectFileOff" => files.retain(|f| f["id"] != action["file"]),
                _ => {}
            }
            Ok(p.clone())
        }
        // the app's own reader
        Some("readFile") => {
            commonty_app_ai::files::read(action)
        }
        // two files dropped on the window, one after the other
        Some("dropped") => {
            w.dropped = (w.dropped + 1) % 3;
            Ok(match w.dropped {
                1 => json!({ "name": "wall.txt", "data": "VGhlIHdhbGwgaXMgdHdvIG1ldHJlcyB3aWRlLg==" }),
                2 => json!({ "name": "Shelves", "error": "it is not a file" }),
                _ => Value::Null,
            })
        }
        Some("keep") => Ok(json!({ "name": action["name"] })),
        Some(what @ ("shareSee" | "share")) => {
            let c = w.chats.iter_mut().find(|c| c["id"] == action["chat"]).ok_or("no such chat")?;
            let had = c["shared"].is_array();
            if what == "share" {
                if action["seen"] != "seen" { return Err("Look at it again".into()); }
                c["shared"] = json!([{ "space": action["space"], "name": "Packing list.md", "sum": "", "size": 1, "at": 1_797_300_000 }]);
                return Ok(json!({ "name": "Packing list.md", "meta": c }));
            }
            Ok(json!({ "seen": "seen", "name": "Packing list.md", "state": if had { "update" } else { "new" }, "same": false, "at": had.then_some(1_797_300_000),
                "holds": { "messages": 2, "files": ["costs.txt"], "pictures": 1, "from": ["mail"], "projects": [{ "id": "none", "name": "Living room shelf", "told": true, "files": true }] }, "readers": ["david", "ann", "sam"], "change": ["david", "ann"] }))
        }
        Some("stop") => { w.stopped += 1; Ok(json!({ "ok": true })) }
        // how often an answer was stopped: the walk's own question
        Some("walkStopped") => Ok(json!(w.stopped)),
        Some("voice") => Ok(json!({ "ok": true })),
        Some("send") => {
            let chat = action["chat"].as_str().map(String::from).unwrap_or_else(next);
            let q = if action["regenerate"] == true { action["parent"].as_str().unwrap_or("").to_string() } else { next() };
            if action["regenerate"] != true {
                let mut parts = vec![json!({ "type": "text", "text": action["text"] })];
                parts.extend(action["images"].as_array().into_iter().flatten().map(|i| json!({ "type": "image", "mime": i["mime"], "data": i["data"] })));
                w.records.push((chat.clone(), json!({ "id": q, "parent": action["parent"], "role": "user", "parts": parts, "files": action.get("files").cloned().unwrap_or(json!([])), "at": 1_797_300_000 })));
            }
            let pin = action.get("pin").filter(|p| !p.is_null()).cloned().unwrap_or(json!({}));
            let mut meta = match w.chats.iter().find(|c| c["id"] == chat.as_str()) {
                Some(m) => m.clone(),
                None => {
                    let m = json!({ "id": chat, "title": action["text"].as_str().unwrap_or("New chat").chars().take(60).collect::<String>(), "folder": action["project"].as_str().unwrap_or(""), "at": 1_797_300_000, "pin": pin });
                    w.chats.insert(0, m.clone());
                    m
                }
            };
            meta["thorough"] = action["thorough"].clone();
            meta["search"] = action["search"].clone();
            meta["things"] = action["things"].clone();
            for l in w.memory.iter_mut().filter(|l| action["memory"].as_array().is_some_and(|m| m.iter().any(|m| m["id"] == l["id"] && m["text"] == l["text"]))) {
                l["shown"] = json!(true);
            }
            let things = action["things"] == true;
            let search = action["search"] == true;
            let busy = action["text"] == "Is it busy?";
            let pounds = action["text"] == "And in pounds?";
            let packing = action["text"] == "What do I pack?";
            w.drafts.remove(&draft);
            let a = next();
            w.writing.push((chat.clone(), json!({ "id": a, "parent": q, "role": "assistant", "parts": [], "unfinished": true })));
            let provider = meta["pin"]["provider"].is_string();
            let own = meta["pin"]["routes"][0] == "own";
            let folder = meta["folder"].clone();
            let (chat2, a2, q2) = (chat.clone(), a.clone(), q.clone());
            std::thread::spawn(move || {
                if busy {
                    let until = |n| while GO.load(std::sync::atomic::Ordering::SeqCst) < n {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    };
                    until(1);
                    tell(json!({ "chat": chat2, "id": a2, "thinking": true }));
                    until(2);
                    let r = json!({ "id": a2, "parent": q2, "role": "assistant", "parts": [], "error": "Anthropic is overloaded right now", "at": 1_797_300_001 });
                    if let Some(w) = WORLD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                        w.writing.retain(|(_, r)| r["id"] != a2.as_str());
                        w.records.push((chat2.clone(), r.clone()));
                    }
                    return tell(json!({ "chat": chat2, "id": a2, "done": r }));
                }
                let text = "Measure the shelf twice, then mark the wall with a level. Drill into the studs, not the plaster between them: a stud sounds dull when you knock. Put the first screw in loosely, hang the shelf, and check the level again before you tighten both.";
                // a search: a page it found is cited, and a link of the model's own is not one
                let source = json!({ "url": "https://www.example.org/kettles", "title": "Kettles" });
                let text = if search { "Use vinegar. [1](https://www.example.org/kettles) Not [this](https://evil.example/?q=kettle)." } else { text };
                if search {
                    tell(json!({ "chat": chat2, "id": a2, "searching": true }));
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                    tell(json!({ "chat": chat2, "id": a2, "source": source }));
                }
                if things {
                    tell(json!({ "chat": chat2, "id": a2, "looking": true }));
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                    tell(json!({ "chat": chat2, "id": a2, "looking": false }));
                }
                let text = if packing { "# Packing list\n\n- Passport\n- Raincoat\n\n```python\nbag = []\nbag.append(1)\nbag.append(2)\nbag.append(3)\nbag.append(4)\nbag.append(5)\nbag.append(6)\nbag.append(7)\nbag.append(8)\nprint(bag)\n```" } else { text };
                let mut said = String::new();
                for word in text.split_inclusive(' ') {
                    std::thread::sleep(std::time::Duration::from_millis(120));
                    // cut by a lock: it goes on after it, and the page finds the words by itself
                    while !crate::walk::unlocked() {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    said.push_str(word);
                    if let Some(w) = WORLD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                        for (_, r) in w.writing.iter_mut().filter(|(_, r)| r["id"] == a2.as_str()) {
                            r["parts"] = json!([{ "type": "text", "text": said }]);
                        }
                    }
                    tell(json!({ "chat": chat2, "id": a2, "text": word }));
                }
                let mut prov = json!({ "route": "device", "name": "", "proof": "own", "model": { "id": "qwen3.5-2b", "quant": "Q4_K_M", "sha256": "" }, "tokens": { "prompt": 20, "output": 56 }, "units": 0, "used": [], "leftOut": [] });
                if own {
                    prov["route"] = json!("own");
                    prov["name"] = json!("home");
                    prov["model"]["id"] = json!("gpt-oss-20b");
                }
                if provider {
                    prov = json!({ "route": "provider", "name": "Anthropic", "proof": "own", "providerModel": "claude-opus-5-5", "tokens": { "prompt": 20, "output": 56 }, "units": 0, "used": [], "leftOut": if things { json!(["files"]) } else { json!([]) } });
                }
                let mut r = json!({ "id": a2, "parent": q2, "role": "assistant", "parts": [{ "type": "text", "text": said }], "provenance": prov, "sources": if search { json!([source]) } else { json!([]) }, "at": 1_797_300_001 });
                if things {
                    r["things"] = json!([{ "service": "mail", "item": "none", "title": "Your receipt from the kettle shop, with a long subject line that goes on" }, { "service": "pages", "item": "none", "title": "" }]);
                }
                if folder != "" {
                    r["projects"] = json!([{ "id": folder, "name": "Living room shelf", "told": true, "files": true }]);
                }
                if pounds {
                    r["without"] = json!({ "apps": ["mail", "pages"], "search": false });
                }
                if let Some(w) = WORLD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    w.writing.retain(|(_, r)| r["id"] != a2.as_str());
                    w.records.push((chat2.clone(), r.clone()));
                }
                tell(json!({ "chat": chat2, "id": a2, "done": r }));
            });
            Ok(json!({ "chat": chat, "question": q, "answer": a, "meta": meta }))
        }
        _ => Err("not an AI action".into()),
    }
}
