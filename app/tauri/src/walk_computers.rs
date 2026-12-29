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
        add(json!({ "id": "0123456789abcdef", "name": "dev", "os": "nixos", "cpuMillis": 4000, "memory": 8u64 << 30, "running": true, "trashed": 0, "box": "home2", "kind": "computer", "ours": false }), disks(16, 48));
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
    c
}

fn view(m: &Made) -> Value {
    commonty_app_computers::computers::shown(&raw(m), "david")
}

/// dev's apps: how each is, the version of its recipe, and what went wrong
static APPS: Mutex<std::collections::BTreeMap<String, (&'static str, u32, &'static str)>> = Mutex::new(std::collections::BTreeMap::new());

/// What the computer says of them (app/computers/src/apps.sh, `state`)
fn apps_said(w: &std::collections::BTreeMap<String, (&'static str, u32, &'static str)>) -> String {
    let all = commonty_app_computers::apps::recipes().unwrap_or_default();
    let of = |app: &str| all.iter().find(|r| r.id == app).map_or(("1", 1), |r| (r.series.as_str(), r.opens));
    w.iter().fold("room 4096 3000 6000 20000 debian\n".to_string(), |s, (app, (state, rev, why))| s + &format!("{app} {state} {rev} {} {} {} {why}\n", of(app).0, of(app).1, u8::from(why.starts_with("the update"))))
}

/// The app's own daily look at a computer with an old PostgreSQL, a FreshRSS
/// whose next version does not start, and an Uptime Kuma a Reset took. Only
/// ssh is made up: it says the above, and notes what it is asked to do.
/// Whether the look asked for this many things
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn apps_day(first: bool, asks: usize) -> Result<(), String> {
    const SSH: &str = r#"for s; do :; done
case "$s" in *"set -- state"*) printf %s "$SAYS" ;; *) printf "%s\n" "$s" | sed -n "s/.*set -- \(install\|update\) \([a-z-]*\)$/\1 \2/p" >>"$ASKED" ;; esac"#;
    let mut w = APPS.lock().unwrap_or_else(|e| e.into_inner());
    if first {
        w.extend([("postgres", ("running", 0, "")), ("freshrss", ("running", 0, "")), ("uptime-kuma", ("gone", 1, ""))].map(|(a, s)| (a.to_string(), s)));
    }
    let (says, asked) = (apps_said(&w), std::env::temp_dir().join(format!("commonty-walk-apps-{}", std::process::id())));
    std::fs::write(&asked, "").map_err(|e| e.to_string())?;
    let login = || {
        let mut ssh = std::process::Command::new("sh");
        ssh.args(["-c", SSH, "ssh"]).env("SAYS", &says).env("ASKED", &asked);
        commonty_app_computers::keys::Login { ssh, user: "david", keys: &[], carry: &|_| {} }
    };
    let n = commonty_app_computers::apps::looked(&login)?;
    let did = std::fs::read_to_string(&asked).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&asked);
    if (n, did.lines().count()) != (asks, asks) {
        return Err(format!("the daily look asked for {n}: {did}"));
    }
    for (what, app) in did.lines().filter_map(|l| l.split_once(' ')) {
        if let Some(a) = w.get_mut(app) {
            a.0 = if what == "update" { "updating" } else { "installing" };
        }
    }
    Ok(())
}

/// the way to the one computer it reaches: since when, and what is open here
static REACHED: Mutex<Option<std::collections::BTreeMap<u64, u64>>> = Mutex::new(None);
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
/// the computer being saved, since when
static SAVING: Mutex<Option<(String, Instant)>> = Mutex::new(None);
/// how many of a computer's backups were deleted
static SAVES_GONE: Mutex<std::collections::BTreeMap<String, usize>> = Mutex::new(std::collections::BTreeMap::new());
fn saves_of(id: &str) -> usize {
    let had = if id == "0123456789abcdef" { 40 } else { 2 };
    had - SAVES_GONE.lock().unwrap_or_else(|e| e.into_inner()).get(id).copied().unwrap_or(0).min(had)
}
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
                    { "at": t - 9 * 86_400, "what": "created" },
                    { "at": t - 5 * 86_400 - 600, "what": "failed", "why": "this box has no room for it now" },
                    { "at": t - 5 * 86_400, "what": "started" },
                    { "at": t - 3 * 86_400 - 3600, "what": "box-updated" },
                ],
            });
            let mut v = v;
            if let Some(since) = m.c["grew"].as_str().filter(|_| view(m)["pending"].is_null()) {
                v["events"].as_array_mut().unwrap().push(json!({ "at": t - 60, "what": since }));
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
        // dev's apps: one there, one whose install fails once, the rest to install
        "apps" => {
            let mut w = APPS.lock().unwrap_or_else(|e| e.into_inner());
            let v = commonty_app_computers::apps::shown(&apps_said(&w));
            for (app, a) in w.iter_mut() {
                match (a.0, app.as_str()) {
                    ("updating", "freshrss") => *a = ("running", a.1, "the update did not start, and the version before is back"),
                    ("installing" | "updating", _) => *a = ("running", 1, ""),
                    _ => {}
                }
            }
            v
        }
        what @ ("appInstall" | "appStop" | "appStart" | "appRemove") => {
            let mut w = APPS.lock().unwrap_or_else(|e| e.into_inner());
            let app = action["app"].as_str().unwrap_or_default();
            if what == "appRemove" {
                w.remove(app);
                return Ok(Value::Null);
            }
            let again = w.contains_key(app);
            w.insert(app.into(), match what { "appStop" => ("stopped", 1, ""), "appStart" => ("running", 1, ""), _ if again => ("installing", 0, ""), _ => ("failed", 0, "E: no room") });
            Ok(Value::Null)
        }
        "appPassword" => Ok(json!({ "password": "0".repeat(32) })),
        // a way there that takes a second, two programs, and any port but 1
        "reach" => {
            // the first login takes its time
            if REACHED.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            let mut w = REACHED.lock().unwrap_or_else(|e| e.into_inner());
            let open = w.get_or_insert_with(Default::default);
            let mut ports = vec![(3000, Some("node")), (5432, None)];
            ports.extend(open.keys().filter(|p| ![3000, 5432].contains(*p)).map(|p| (*p, None)));
            Ok(json!({ "ports": ports.iter().map(|(p, n)| json!({ "port": p, "name": n, "here": open.get(p) })).collect::<Vec<_>>() }))
        }
        "reachOpen" => {
            let port = action["port"].as_u64().unwrap_or(0);
            if port == 1 {
                return Err("nothing answers there".into());
            }
            let mut w = REACHED.lock().unwrap_or_else(|e| e.into_inner());
            let open = &mut w.as_mut().ok_or("not connected to it")?;
            Ok(json!({ "here": *open.entry(port).or_insert(if port == 5432 { 40_123 } else { port }) }))
        }
        "reachEnd" => {
            *REACHED.lock().unwrap_or_else(|e| e.into_inner()) = None;
            Ok(json!({ "ended": true }))
        }
        // dev is saved each day; build's last did not work, old is long gone
        "saves" => {
            let day = |n: u64| json!({ "at": 1_797_050_000u64 - n * 86_400, "save": format!("{n:016x}") });
            let dev = id == "0123456789abcdef";
            let step = commonty_app_computers::saves::Step { what: "saving", done: 12, of: 40 };
            let doing = SAVING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|(i, at)| *i == id && at.elapsed().as_secs() < 3);
            Ok(json!({ "saves": ((if dev { 40 } else { 2 }) - saves_of(&id) as u64..if dev { 40 } else { 2 }).map(day).collect::<Vec<_>>(), "doing": if doing { json!("save") } else { Value::Null }, "step": step, "bytes": saves_of(&id) as u64 * (300 << 20), "failed": "save",
                "error": if dev || doing { Value::Null } else { json!("your storage has no room for its save: it takes 12.4 GB") } }))
        }
        "savesKept" => Ok(json!({ "computers": [
            { "id": "0123456789abcdef", "name": "dev", "here": true, "at": 1_797_050_000u64, "count": 40, "bytes": 12u64 << 30, "os": "nixos", "cores": 4.0, "memory": 8.0, "disk": 64 },
            { "id": "f123456789abcdef", "name": "attic", "here": false, "at": 1_795_000_000u64, "count": 2, "bytes": 3u64 << 30, "os": "debian", "cores": 1.0, "memory": 2.0, "disk": 32 },
        ] })),
        "saveSize" => Ok(json!({ "bytes": 180 << 20 })),
        "deleteSaves" => {
            let n = if action["save"].is_null() { saves_of(&id) } else { 1 };
            *SAVES_GONE.lock().unwrap_or_else(|e| e.into_inner()).entry(id).or_default() += n;
            Ok(json!({ "deleted": n }))
        }
        "goBack" if action["pin"] != "123456" => Err("wrong PIN".into()),
        "saveNow" | "goBack" => {
            *SAVING.lock().unwrap_or_else(|e| e.into_inner()) = Some((id, Instant::now()));
            Ok(json!({ "doing": true }))
        }
        "createFrom" => {
            let mut a = action.clone();
            a["do"] = json!("create");
            a["image"] = json!("nixos");
            drop(w);
            computers(&a)
        }
        "access" => {
            let mut v = commonty_app_computers::computers::key_shown(&ed25519_dalek::SigningKey::from_bytes(&[7; 32]));
            v["opened"] = json!({ "0123456789abcdef": 1_797_092_800u64 });
            if action["id"].is_string() {
                v["its"] = commonty_app_computers::computers::key_shown(&ed25519_dalek::SigningKey::from_bytes(&[8; 32]));
            }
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
        "resize" => {
            let to = action["disk"].as_u64().ok_or("how large")? << 30;
            let m = w.iter_mut().find(|m| m.c["id"] == id.as_str()).ok_or("no computer of yours by that id")?;
            let had = m.c["rootBytes"].as_u64().unwrap_or(0) + m.c["homeBytes"].as_u64().unwrap_or(0);
            // its box has 300 GB free; past 900 it refuses, late
            if to - had > 300 << 30 && to < 900 << 30 {
                return Err(format!("its box, {}, has 300 GB of disk free", m.c["box"].as_str().unwrap_or("")));
            }
            m.since = Instant::now();
            m.c["pending"] = json!("resize");
            if to < 900 << 30 {
                let (root, _) = commonty_control_worker::games::disks(to);
                (m.c["rootBytes"], m.c["homeBytes"], m.c["grew"]) = (json!(root), json!(to - root), json!("resized"));
                (m.c["failed"], m.c["resizeFailed"]) = (Value::Null, json!(false));
            } else {
                (m.c["failed"], m.c["resizeFailed"]) = (json!("the disk its computers are on is full"), json!(true));
            }
            Ok(view(m))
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
            if m.c["grew"].is_string() {
                m.c["grew"] = json!("started");
            }
            m.c["running"] = json!(matches!(what, "start" | "restart") || (what == "rebuild" && m.c["running"] == true));
            m.c["trashed"] = json!(if what == "delete" { 1_797_000_000u64 } else { 0 });
            Ok(view(m))
        }
        other => Err(format!("{other:?}: not a computers action")),
    }
}
