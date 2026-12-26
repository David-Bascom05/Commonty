#[allow(unused_imports)]
use crate::services::prelude::*;
// The walk's computers, made up: david's dev running, an old one in Trash,
// a game server (a VM the Computers page never shows), and a new one that
// comes up a moment after it is made. Answered in the controller's words and
// shown as the app shows them (computers::shown); what each is doing now in
// the box's words (computers::now_shown)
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
        let disks = |root: u64, home: u64| json!({ "rootBytes": root << 30, "homeBytes": home << 30 });
        let mut add = |mut c: Value, d: Value| {
            c.as_object_mut().unwrap().extend(d.as_object().unwrap().clone());
            w.push(Made { c, since: at });
        };
        add(json!({ "id": "0123456789abcdef", "name": "dev", "os": "nixos", "cpuMillis": 4000, "memory": 8u64 << 30, "running": true, "trashed": 0, "box": "home2", "kind": "computer", "ours": false, "canRename": true }), disks(16, 48));
        add(json!({ "id": "2123456789abcdef", "name": "ci", "os": "nixos", "cpuMillis": 2000, "memory": 4u64 << 30, "running": false, "trashed": 0, "box": "home3", "kind": "computer", "ours": true }), disks(8, 24));
        add(json!({ "id": "3123456789abcdef", "name": "mc", "os": "nixos", "cpuMillis": 2000, "memory": 4u64 << 30, "running": true, "trashed": 0, "box": "home3", "kind": "game-server" }), disks(8, 8));
        add(json!({ "id": "1123456789abcdef", "name": "old", "os": "nixos", "cpuMillis": 1000, "memory": 2u64 << 30, "running": false, "trashed": 1_797_000_000, "box": "home3", "kind": "computer" }), disks(8, 8));
    }
    w
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
static OPEN: Mutex<Option<commonty_app_computers::terminal::Terminals>> = Mutex::new(None);
/// Settings, Open terminal in: Commonty
pub(crate) static TERMINAL_HERE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Computers settings, what a new computer starts with
pub(crate) static NEW: Mutex<Value> = Mutex::new(Value::Null);

/// the next change is refused, as a controller with its box's orders full
pub(crate) static REFUSES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn raw(m: &Made) -> Value {
    let mut c = m.c.clone();
    let ms = m.since.elapsed().as_millis();
    // an order is with its box for a moment; a restart is two, a stop and
    // a start, as the controller sends it
    if c["pending"] == "restart" {
        c["pending"] = if ms < 1500 { json!("stop") } else if ms < 3000 { json!("start") } else { Value::Null };
    } else if c["pending"].is_string() && ms > 1500 {
        c["pending"] = Value::Null;
    }
    if c["pending"].is_null() {
        c["renaming"] = Value::Null;
    }
    c
}

/// the walk's own device, whose key made dev
fn this_key() -> (String, String) {
    let v = commonty_app_computers::computers::key_shown(&ed25519_dalek::SigningKey::from_bytes(&[7; 32]));
    (v["key"].as_str().unwrap_or_default().to_string(), "laptop".into())
}

/// The keys dev lets in, and those it is still to let go of, as its box
/// says them; one is on its way for a moment
static KEYS: Mutex<Vec<(String, String, bool, Instant)>> = Mutex::new(Vec::new());

fn keys(v: &mut Value) {
    let mut k = KEYS.lock().unwrap_or_else(|e| e.into_inner());
    if k.is_empty() {
        let bare = this_key().0.split(' ').take(2).collect::<Vec<_>>().join(" ");
        k.push((bare, String::new(), true, Instant::now() - std::time::Duration::from_secs(5)));
    }
    k.retain(|k| k.2 || k.3.elapsed().as_millis() < 1500);
    let one = |k: &(String, String, bool, Instant)| json!({ "key": k.0, "name": k.1, "due": k.3.elapsed().as_millis() < 1500 });
    v["keys"] = k.iter().filter(|k| k.2).map(one).collect();
    v["leaving"] = k.iter().filter(|k| !k.2).map(one).collect();
}

fn view(m: &Made) -> Value {
    commonty_app_computers::computers::shown(&raw(m), "david")
}

/// this computer has no terminal program
pub(crate) static NO_TERMINAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// the controller not answering the list while set, as a slow start or a
/// sync holding the device's client would leave it
pub(crate) static LIST_HANGS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// the controller's list failing with this, the last answer kept
pub(crate) static LIST_FAILS: Mutex<Option<String>> = Mutex::new(None);

/// what dev's box says of its CPU while set: a share, or null for not known
pub(crate) static CPU: Mutex<Option<Value>> = Mutex::new(None);
/// how long, in ms, a box takes to say what its computers do
pub(crate) static BOX_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// until when the app has no connection to the boxes: a look fails at once
pub(crate) static CONNECTS: Mutex<Option<Instant>> = Mutex::new(None);
/// dev's numbers as kept on the device from three minutes ago
fn kept_nows() -> Value {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) - 180;
    let gib = 1u64 << 30;
    let v = json!({ "running": true, "since": 1_796_837_200u64, "cpuMillis": 4000, "cpu": 0.61, "memory": { "used": 3 * gib, "total": 8 * gib },
        "root": { "used": 6 * gib, "total": 16 * gib }, "home": { "used": 18 * gib, "total": 48 * gib }, "events": [] });
    let mut v = commonty_app_computers::computers::now_shown(&v, &[]);
    v["at"] = json!(at);
    json!({ "0123456789abcdef": v })
}

fn listed(w: &[Made]) -> Value {
    let all = json!({
        "computers": w.iter().map(raw).collect::<Vec<_>>(),
        "room": { "any": { "cpuMillis": 28000, "memory": 120u64 << 30, "box": "home2" }, "mine": { "cpuMillis": 6000, "memory": 24u64 << 30, "box": "home3" } },
    });
    let mut v = commonty_app_computers::computers::list_shown(&all, "david");
    v["nows"] = kept_nows();
    v
}

pub(crate) fn computers(action: &Value) -> Result<Value, String> {
    if action["do"] == "list" {
        let began = Instant::now();
        while LIST_HANGS.load(std::sync::atomic::Ordering::SeqCst) && began.elapsed().as_secs() < 60 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if let Some(e) = LIST_FAILS.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            let mut kept = listed(&seeded());
            kept["error"] = json!(e);
            return Ok(kept);
        }
    }
    let mut w = seeded();
    let id = action["id"].as_str().unwrap_or("").to_string();
    match action["do"].as_str().unwrap_or("") {
        // the last answer, kept on this device: never the network
        "list" | "known" => Ok(listed(&w)),
        "now" => {
            let m = w.iter().find(|m| m.c["id"] == id.as_str()).ok_or("no computer of yours by that id")?;
            if CONNECTS.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| Instant::now() < t) {
                return Err("not connected to the fleet".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(BOX_MS.load(std::sync::atomic::Ordering::SeqCst)));
            let running = view(m)["state"] == "running";
            let gib = 1u64 << 30;
            let t = 1_797_100_000u64;
            // a little movement each look, as a live page would see
            let wobble = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) % 7) as f64 / 100.0;
            let cpu = CPU.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let v = json!({
                "running": running, "since": if running { json!(t - 3 * 86_400 - 3600) } else { Value::Null },
                "cpuMillis": m.c["cpuMillis"], "cpu": if running { cpu.unwrap_or(json!(0.23 + wobble)) } else { Value::Null },
                "memory": { "used": if running { json!(m.c["memory"].as_u64().unwrap_or(0) / 100 * 41) } else { Value::Null }, "total": m.c["memory"] },
                "root": if running { json!({ "used": 6 * gib, "total": 16 * gib }) } else { Value::Null },
                "home": if running { json!({ "used": 19 * gib, "total": 48 * gib }) } else { Value::Null },
                "events": [
                    { "at": t - 3 * 86_400 - 3600, "what": "box-updated" },
                    { "at": t - 5 * 86_400, "what": "started" },
                    { "at": t - 5 * 86_400 - 600, "what": "failed", "why": "this box has no room for it now" },
                    { "at": t - 9 * 86_400, "what": "created" },
                ],
            });
            let mut v = v;
            // ci's box is one from before keys could be changed
            if m.c["id"] == "0123456789abcdef" {
                keys(&mut v);
            }
            let mut v = commonty_app_computers::computers::now_shown(&v, &[t - 7200]);
            v["at"] = json!(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
            Ok(v)
        }
        "terminal" if REFUSES.swap(false, std::sync::atomic::Ordering::SeqCst) =>
            Err("No terminal opened. xterm: it stopped".into()),
        "terminal" => Ok(json!({ "opened": !NO_TERMINAL.load(std::sync::atomic::Ordering::SeqCst) })),
        // the app's own terminal, a shell of this computer in the made-up
        // one's place: what is typed, printed and drawn is real, and dev's
        // way there too (walk_ssh.rs) when WALK_SSHD names an ssh server
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        "terminalHere" => {
            let mut local = std::process::Command::new("sh");
            local.env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).env("PS1", "david@dev:~$ ").env("TERM", "xterm-256color").env("LANG", "C.UTF-8").current_dir("/");
            #[cfg(target_os = "linux")]
            let local = if action["id"] == "0123456789abcdef" { crate::walk_ssh::command("dev")?.unwrap_or(local) } else { local };
            let size = |k: &str| action[k].as_u64().and_then(|n| u16::try_from(n).ok()).unwrap_or(80);
            let (one, typing) = commonty_app_computers::terminal::run(local, size("cols"), size("rows"))?;
            let n = OPEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().add(&one)?;
            std::thread::spawn(move || typing.run());
            std::thread::spawn(move || one.read(|| {
                if let Some(app) = crate::walk::APP.get() {
                    crate::tell::changed(app, &["computers-terminal"]);
                }
            }));
            Ok(json!({ "terminal": n }))
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        "terminalTake" | "terminalType" | "terminalSize" | "terminalClose" =>
            commonty_app_computers::computers::terminal_told(action, |f| f(OPEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())),
        "access" => {
            let mut v = commonty_app_computers::computers::key_shown(&ed25519_dalek::SigningKey::from_bytes(&[7; 32]));
            v["opened"] = json!({ "0123456789abcdef": 1_797_092_800u64 });
            Ok(v)
        }
        "allowance" => {
            let gib = 1u64 << 30;
            let list = json!({ "computers": w.iter().map(raw).collect::<Vec<_>>() });
            Ok(commonty_app_computers::computers::allowance_shown(&list, &json!({
                "games": [{ "id": "00000000000000a1", "name": "valley", "cpuMillis": 2000, "memory": 4 * gib, "running": true, "trashed": 0, "ours": false, "chipped": { "cpuMillis": 1000, "memory": 2 * gib } }],
                "chippedIn": [{ "server": "craft.dana", "name": "craft", "owner": "dana", "mine": { "cpuMillis": 500, "memory": gib } }],
                "elsewhere": { "free": { "cpuMillis": 500, "memory": gib } },
            })))
        }
        "create" => {
            let a = commonty_app_computers::computers::ask(&format!("{:016x}", w.len() + 0xa0), "david", "ssh-ed25519 AAAA", action)?;
            if w.iter().any(|m| m.c["name"] == a["name"]) {
                return Err("you have a computer by that name already".into());
            }
            let c = json!({ "id": a["id"], "name": a["name"], "os": a["os"], "cpuMillis": a["cpuMillis"], "memory": a["memory"],
                "rootBytes": a["rootBytes"], "homeBytes": a["homeBytes"], "kind": "computer", "ours": a["where"] == "myHardwareOnly",
                "running": true, "trashed": 0, "box": if a["where"] == "myHardwareOnly" { "home3" } else { "home2" }, "pending": "create" });
            w.push(Made { c, since: Instant::now() });
            Ok(view(w.last().unwrap()))
        }
        "rename" => {
            if REFUSES.swap(false, std::sync::atomic::Ordering::SeqCst) {
                return Err("you have a computer by that name already".into());
            }
            let m = w.iter_mut().find(|m| m.c["id"] == id.as_str()).ok_or("no computer of yours by that id")?;
            m.since = Instant::now();
            m.c["renaming"] = m.c["name"].clone();
            m.c["name"] = action["name"].clone();
            m.c["pending"] = json!("rename");
            Ok(view(m))
        }
        "key" => {
            let mut v = json!({});
            keys(&mut v);
            let change = commonty_app_computers::computers::key_change(action, || Ok(this_key()))?;
            {
                let mut k = KEYS.lock().unwrap_or_else(|e| e.into_inner());
                let key = |v: &Value| v["key"].as_str().unwrap_or_default().to_string();
                let gone = key(if change["add"].is_null() { &change["remove"] } else { &change["add"] });
                let had = k.iter().position(|k| k.0 == gone).map(|at| k.remove(at));
                if change["add"].is_null() {
                    k.push((gone, had.map(|h| h.1).unwrap_or_default(), false, Instant::now()));
                } else {
                    k.push((gone, change["add"]["name"].as_str().unwrap_or_default().into(), true, Instant::now()));
                }
            }
            keys(&mut v);
            let v = commonty_app_computers::computers::now_shown(&v, &[]);
            Ok(json!({ "keys": v["keys"], "leaving": v["leaving"] }))
        }
        what @ ("start" | "stop" | "restart" | "rebuild" | "delete" | "restore" | "purge") => {
            if REFUSES.swap(false, std::sync::atomic::Ordering::SeqCst) {
                return Err("that box has as many orders waiting as it takes; try again later".into());
            }
            let at = w.iter().position(|m| m.c["id"] == id.as_str()).ok_or("no computer of yours by that id")?;
            if what == "purge" {
                w.remove(at);
                return Ok(json!({ "id": id, "state": "gone" }));
            }
            let m = &mut w[at];
            m.since = Instant::now();
            m.c["pending"] = json!(what);
            m.c["running"] = json!(matches!(what, "start" | "restart") || (what == "rebuild" && m.c["running"] == true));
            m.c["trashed"] = json!(if what == "delete" { 1_797_000_000u64 } else { 0 });
            Ok(view(m))
        }
        other => Err(format!("{other:?}: not a computers action")),
    }
}
