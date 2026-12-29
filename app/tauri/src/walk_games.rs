// The walk's game servers: the screen's own code (games.rs) on a stand-in
// source with no network. David's Valheim server, Midgard, runs; sam's
// Minecraft server, craft, is one he is invited to; a new one is placed at
// once and runs once its box has its settings. Work behind the screen runs
// at once, so every step sees the same thing.
use crate::games::{Games, Invited, Source};
use commonty_accounts_guests::access::Place;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const ME: [u8; 32] = [1; 32];
const SAM: [u8; 32] = [2; 32];
const ANA: [u8; 32] = [3; 32];
const HOME: [u8; 32] = [9; 32];

struct Server {
    game: String,
    settings: Value,
    vm: bool,
    asleep: bool,
    // its runner is of box release 0.48
    old: bool,
    // its system never answered since its start
    stuck: bool,
    // its game gave up; a runner up to 0.49 starts one only after a stop
    failed: bool,
    console: Vec<String>,
    mods: Vec<Value>,
    players: Vec<String>,
    // its planned stops, where its box knows of such (`gamesPlan`)
    plan: Option<Value>,
}

#[derive(Default)]
struct World {
    games: Vec<Value>,
    boxes: BTreeMap<String, Server>,
    seeded: bool,
    invites: u32,
    dropped: Vec<std::path::PathBuf>,
    chips: Vec<Value>,
    // members invited from a server's page
    added: Vec<[u8; 32]>,
    // the account's storage: each path's versions, oldest first
    store: BTreeMap<String, Vec<(String, Vec<u8>)>>,
    seq: u64,
}

fn server(game: &str, players: &[&str], mods: Vec<Value>) -> Server {
    Server {
        plan: None,
        game: game.into(),
        settings: json!({ "SERVER_NAME": "Midgard", "WORLD": "Midgard" }),
        vm: true,
        asleep: false,
        old: false,
        stuck: false,
        failed: false,
        console: vec!["Game server connected".into(), "Got connection SteamID 7656".into()],
        mods,
        players: players.iter().map(|p| p.to_string()).collect(),
    }
}

fn entry(id: &str, name: &str, game: &str, memory_mib: u64) -> Value {
    json!({
        "id": id, "name": name, "game": game, "cpuMillis": 2000, "memory": memory_mib << 20, "running": true, "trashed": 0,
        "rootBytes": 8u64 << 30, "homeBytes": 24u64 << 30, "box": "home1", "boxKey": hex::encode(HOME), "ours": false, "unmade": false, "purging": false, "failed": "", "pending": null,
        "address": format!("{name}.david.internal"), "thing": commonty_accounts_guests::game_thing(&ME, name),
        "chipIns": [{ "account": hex::encode(ANA), "cpuMillis": 0, "memory": 2048u64 << 20 }],
        "chipped": { "cpuMillis": 0, "memory": 2048u64 << 20 },
        "moving": null, "moveFailed": "", "left": [], "move": { "box": "attic", "ours": true },
    })
}

static AGREED: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);

fn harbor() -> Invited {
    const KIM: [u8; 32] = [9; 32];
    Invited { node: "harbor.kim".into(), name: "harbor".into(), owner: "kim".into(), owner_key: KIM, carrier: HOME, thing: commonty_accounts_guests::game_thing(&KIM, "harbor"), place: Place::Player }
}

fn world() -> std::sync::MutexGuard<'static, World> {
    static W: Mutex<World> = Mutex::new(World { games: vec![], boxes: BTreeMap::new(), seeded: false, invites: 0, dropped: vec![], chips: vec![], added: vec![], store: BTreeMap::new(), seq: 0 });
    let mut w = W.lock().unwrap_or_else(|e| e.into_inner());
    if !w.seeded {
        w.seeded = true;
        w.games.push(entry("00000000000000a1", "midgard", "valheim-bepinex", 4096));
        w.boxes.insert("midgard.david".into(), server("valheim-bepinex", &["ana"], vec![json!({ "name": "Jotunn.dll", "on": true })]));
        let mut craft = server("minecraft", &[], vec![]);
        craft.settings = json!({});
        let mut harbor = server("minecraft", &[], vec![]);
        harbor.settings = json!({});
        w.boxes.insert("harbor.kim".into(), harbor);
        w.boxes.insert("craft.sam".into(), craft);
        // two backups of Midgard kept in storage, and a world of a Valheim
        // server deleted since
        let t = crate::device::now();
        for (id, name, at) in [("00000000000000a1", "midgard", t - 7200), ("00000000000000a1", "midgard", t - 3600), ("00000000000000b2", "oldworld", t - 86400 * 9)] {
            let v = put(&mut w, &commonty_app_games::games_worlds::world_path(id), b"PK\x05\x06walk world".to_vec());
            let path = commonty_app_games::games_worlds::index_path(id);
            let mut i: commonty_app_games::games_worlds::Index = w.store.get(&path).and_then(|l| l.last()).and_then(|(_, b)| serde_json::from_slice(b).ok()).unwrap_or_default();
            i.name = name.into();
            i.game = "valheim-bepinex".into();
            let save = i.worlds.len() as u64 + 1;
            i.worlds.push(commonty_app_games::games_worlds::World { version: v, save, at, bytes: 18, without_mods: false });
            let b = serde_json::to_vec(&i).unwrap_or_default();
            put(&mut w, &path, b);
        }
    }
    w
}

fn put(w: &mut World, path: &str, bytes: Vec<u8>) -> String {
    w.seq += 1;
    let v = format!("1:{}", w.seq);
    w.store.entry(path.to_string()).or_default().push((v.clone(), bytes));
    v
}

// what is next of a plan, as the box says it: here the first of each kind,
// at a time that never comes
fn planned(plan: &Value) -> Value {
    let next = match (&plan["down"][0], &plan["restarts"][0]) {
        (d, _) if d.is_object() => json!({ "kind": "down", "at": d["from"], "until": d["until"], "why": d["why"] }),
        (_, r) if r.is_object() => json!({ "kind": "restart", "at": 4_102_444_800u64 }),
        _ => Value::Null,
    };
    json!({ "next": next, "off": null, "failed": null })
}

pub struct Stand;

// the box says nothing when a game is to stop (`gamesSilent`)
static SILENT: AtomicBool = AtomicBool::new(false);
// a game that does not end by itself, so its server ends it
static CUT: AtomicBool = AtomicBool::new(false);
// or nothing to anyone, not even how it is (`gamesMute`)
static MUTE: AtomicBool = AtomicBool::new(false);
// quiet's game answers the query: three play, and it names one
static COUNTED: AtomicBool = AtomicBool::new(false);
// or only after a while (`gamesSlow`)
static SLOW: AtomicBool = AtomicBool::new(false);
// the controller answers as those up to 0.48 do (`gamesOld`)
static OLD: AtomicBool = AtomicBool::new(false);
// no box has made its games image yet (`gamesNoImage`)
static NO_IMAGE: AtomicBool = AtomicBool::new(false);
// a game that only a strong password keeps guests from is without one (`gamesGuestsClosed`)
static CLOSED: AtomicBool = AtomicBool::new(false);
static MANAGER: AtomicBool = AtomicBool::new(false);

pub fn set(value: &Value) {
    // a server of the member's whose box has never answered, then does (`gamesQuiet`)
    if let Some(quiet) = value["gamesQuiet"].as_bool() {
        let mut w = world();
        if quiet {
            w.games.push(entry("00000000000000c3", "quiet", "valheim-bepinex", 4096));
            // and a Satisfactory server with no mods yet
            w.games.push(entry("00000000000000d4", "plant", "satisfactory", 12288));
            let mut s = server("satisfactory", &[], vec![]);
            s.settings = json!({});
            w.boxes.insert("plant.david".into(), s);
            w.games.push(entry("00000000000000e5", "exiles", "conan-exiles-enhanced", 8192));
            let mut s = server("conan-exiles-enhanced", &[], vec![json!({ "name": "Pippi.pak", "on": true })]);
            s.settings = json!({});
            w.boxes.insert("exiles.david".into(), s);
            w.games.push(entry("00000000000000b8", "hearth", "vintage-story", 3072));
            let mut s = server("vintage-story", &[], vec![json!({ "name": "carryon_1.9.0.zip", "on": true })]);
            s.settings = json!({});
            w.boxes.insert("hearth.david".into(), s);
            w.games.push(entry("00000000000000f6", "knox", "project-zomboid", 6144));
            let mut s = server("project-zomboid", &[], vec![]);
            s.settings = json!({});
            s.old = true;
            w.boxes.insert("knox.david".into(), s);
            // and one whose box has no newer system for it
            w.games.push(entry("00000000000000a7", "county", "project-zomboid", 6144));
            let mut s = server("project-zomboid", &[], vec![]);
            s.settings = json!({});
            s.old = true;
            w.boxes.insert("county.david".into(), s);
        } else {
            let mut s = server("valheim-bepinex", &[], vec![]);
            s.settings = json!({ "SERVER_NAME": "Quiet hall" });
            w.boxes.insert("quiet.david".into(), s);
        }
        drop(w);
        // servers made elsewhere, on the list now: the app asks for it once a minute
        games_of_walk().list_heard(&Stand, Stand.controller("games", &Value::Null));
    }
    // Midgard's new box has its world (`gamesMoved`)
    if value["gamesMoved"] == true {
        if let Some(e) = world().games.iter_mut().find(|g| g["name"] == "midgard") {
            (e["moving"], e["running"], e["box"], e["move"]) = (Value::Null, json!(true), json!("attic"), json!({ "no": "no other box can take it yet" }));
            e["left"] = json!([{ "box": "home1", "since": crate::device::now(), "started": true }]);
        }
        if let Some(s) = world().boxes.get_mut("midgard.david") { s.vm = true; }
        games_of_walk().list_heard(&Stand, Stand.controller("games", &Value::Null));
    }
    // its box cannot be reached, by the controller either; found again, the
    // server made meanwhile goes (`gamesGone`)
    if let Some(gone) = value["gamesGone"].as_bool() {
        MUTE.store(gone, Ordering::SeqCst);
        let mut w = world();
        for e in w.games.iter_mut().filter(|g| g["name"] == "midgard") {
            e["move"] = if gone { json!({ "no": "its box cannot be reached, so it stays there" }) } else { json!({ "box": "home1", "ours": true }) };
        }
        if !gone { w.games.retain(|g| g["made"] != true); }
        drop(w);
        games_of_walk().list_heard(&Stand, Stand.controller("games", &Value::Null));
    }
    // a mod's file dropped on the window (`gamesDrop`)
    if let Some(name) = value["gamesDrop"].as_str() {
        let at = std::env::temp_dir().join(name);
        std::fs::write(&at, b"a mod").unwrap();
        world().dropped = vec![at];
    }
    // sam's craft is this member's to manage, and its owner turned it off
    if let Some(on) = value["gamesManager"].as_bool() { MANAGER.store(on, Ordering::SeqCst); }
    if let Some(off) = value["gamesOff"].as_bool() {
        if let Some(s) = world().boxes.get_mut("craft.sam") { s.vm = !off; s.asleep = false; }
    }
    // Midgard started, and its system never answering (`gamesStuck`)
    if value["gamesStuck"] == true {
        if let Some(s) = world().boxes.get_mut("midgard.david") { s.stuck = true; }
        // as after any start, what was heard of it before is gone
        let _ = games(&json!({ "do": "start", "id": "00000000000000a1" }));
        if let Some(s) = world().boxes.get_mut("midgard.david") { s.stuck = true; }
    }
    // Midgard has an older version of a mod (`gamesOldMod`), or that one no more
    if let Some(on) = value["gamesOldMod"].as_bool() {
        if let Some(s) = world().boxes.get_mut("midgard.david") {
            s.mods.retain(|m| !m["name"].as_str().is_some_and(|n| n.starts_with("walk-Torch-")));
            if on { s.mods.push(json!({ "name": "walk-Torch-0.9.0", "on": true })); }
        }
    }
    // each server works as hard as it can (`gamesBusy`)
    if let Some(on) = value["gamesBusy"].as_bool() { BUSY.store(on, Ordering::SeqCst); }
    if value["gamesPlan"] == true {
        if let Some(s) = world().boxes.get_mut("midgard.david") { s.plan = Some(json!({ "restarts": [], "down": [], "warn": [30, 10, 1], "zone": [] })); }
    }
    // Midgard's game gives up (`gamesFailed`)
    if value["gamesFailed"] == true {
        if let Some(s) = world().boxes.get_mut("midgard.david") { s.failed = true; }
    }
    if let Some(on) = value["gamesHeard"].as_bool() { GUS.store(if on { 2 } else { 0 }, Ordering::SeqCst); }
    if let Some(on) = value["gamesNoImage"].as_bool() { NO_IMAGE.store(on, Ordering::SeqCst); }
    if let Some(on) = value["gamesOld"].as_bool() { OLD.store(on, Ordering::SeqCst); }
    if let Some(on) = value["gamesCut"].as_bool() { CUT.store(on, Ordering::SeqCst); }
    if let Some(on) = value["gamesSilent"].as_bool() { SILENT.store(on, Ordering::SeqCst); }
    if let Some(on) = value["gamesCounted"].as_bool() { COUNTED.store(on, Ordering::SeqCst); }
    if let Some(on) = value["gamesMute"].as_bool() { MUTE.store(on, Ordering::SeqCst); }
    if let Some(on) = value["gamesGuestsClosed"].as_bool() { CLOSED.store(on, Ordering::SeqCst); }
    if let Some(on) = value["gamesSlow"].as_bool() { SLOW.store(on, Ordering::SeqCst); }
    // somebody plays on Sam's server (`gamesOn`)
    if let Some(name) = value["gamesOn"].as_str() {
        if let Some(s) = world().boxes.get_mut("craft.sam") { s.players = vec![name.into()]; }
    }
    // Sam's server is stopped (`gamesOff`), or asleep (`gamesAsleep`)
    let craft = |vm: bool, asleep: bool| if let Some(s) = world().boxes.get_mut("craft.sam") { (s.vm, s.asleep) = (vm, asleep); };
    if let Some(off) = value["gamesOff"].as_bool() { craft(!off, false); }
    if value["gamesAsleep"] == true { craft(false, true); }
}

fn shown(s: &Server) -> Value {
    let unset = ["DIFFICULTY", "GAMEMODE", "MAX_PLAYERS", "VIEW_DISTANCE", "WHITELIST"].into_iter().filter(|v| s.game == "minecraft" && s.settings.get(v).is_none()).collect::<Vec<_>>();
    json!({ "unset": unset, "game": { "catalogue": s.game }, "settings": s.settings, "secrets": [{ "label": "Password", "value": "walk-only-not-a-secret" }],
        "guests_closed": CLOSED.load(Ordering::SeqCst).then_some("Guests can't join yet."),
        "update_on_start": false, "auto_stop": { "enabled": true, "after_secs": 900 }, "backup_every_secs": 900 })
}

// whether a server by that name is there: the records hold nobody of one that is not
fn there(thing: &str) -> bool {
    let name = thing.rsplit(':').next().unwrap_or_default();
    name == "craft" || world().games.iter().any(|g| g["name"] == name)
}

impl Source for Stand {
    fn me(&self) -> Result<(String, [u8; 32]), String> {
        Ok(("david".into(), ME))
    }

    fn controller(&self, op: &str, p: &Value) -> Result<Value, String> {
        let mut w = world();
        match op {
            "games" => Ok(json!({ "games": w.games, "chippedIn": w.chips,
                // three boxes of one's own that offer a quarter of themselves
                "room": { "any": { "cpuMillis": 4000, "memory": 8_321_499_136u64, "box": "home1" }, "mine": { "cpuMillis": 2250, "memory": 5_153_751_040u64, "box": "home1" } },
                "elsewhere": { "running": 1, "most": 1, "free": { "cpuMillis": 2000, "memory": 4096u64 << 20 } } })),
            "game-create" if p["game"] == "satisfactory" && NO_IMAGE.load(Ordering::SeqCst) => Err("409: no-box: no box that may run it has the games image ready".into()),
            // as the controllers up to 0.48 say it (`gamesOld`)
            "game-create" if p["game"] == "satisfactory" && OLD.load(Ordering::SeqCst) => Err("409: no-box: no box that may run it has room for it now".into()),
            "game-create" if p["game"] == "satisfactory" => Err("refused no-box: this server needs 12 GB of memory and 4 cores. The most free on one box is 3 GB of memory and 2 cores on your boxes, and 6 GB of memory and 8 cores on other people's. No box is large enough: it needs a larger one added.".into()),
            "game-create" => {
                let id = p["id"].as_str().unwrap_or_default();
                let name = p["name"].as_str().unwrap_or_default();
                let game = p["game"].as_str().unwrap_or_default();
                let mut e = entry(id, name, game, p["memory"].as_u64().unwrap_or(0) >> 20);
                e["chipIns"] = json!([]);
                e["made"] = json!(MUTE.load(Ordering::SeqCst));
                e["chipped"] = json!({ "cpuMillis": 0, "memory": 0 });
                w.games.push(e.clone());
                let mut s = server(game, &[], vec![]);
                s.settings = json!({});
                s.console.clear();
                w.boxes.insert(format!("{name}.david"), s);
                // under way when it is answered, as the controller says it: the
                // app asks for the list again within seconds, not a minute
                e["pending"] = json!("create");
                Ok(e)
            }
            "game-change" => {
                let id = p["id"].as_str().unwrap_or_default();
                let what = p["do"].as_str().unwrap_or_default();
                if what == "purge" {
                    let at = w.games.iter().position(|g| g["id"] == id).ok_or("no game server of yours by that id")?;
                    return Ok(w.games.remove(at));
                }
                let e = w.games.iter_mut().find(|g| g["id"] == id).ok_or("no game server of yours by that id")?;
                match what {
                    "resize" => e["memory"] = p["memory"].clone(),
                    "start" | "restart" | "restore" => {
                        e["running"] = json!(true);
                        e["trashed"] = json!(0);
                    }
                    "stop" => e["running"] = json!(false),
                    "move" => {
                        e["running"] = json!(false);
                        e["moving"] = json!({ "step": "filling", "since": 1, "box": "attic", "boxKey": hex::encode(HOME), "ours": true, "node": format!("arriving.{}.david", e["name"].as_str().unwrap_or_default()) });
                    }
                    "move-stay" => e["moving"] = Value::Null,
                    "delete" => {
                        e["running"] = json!(false);
                        e["trashed"] = json!(1);
                    }
                    _ => {}
                }
                let e = e.clone();
                let node = format!("{}.david", e["name"].as_str().unwrap_or_default());
                if let Some(s) = w.boxes.get_mut(&node) {
                    s.vm = e["running"] == true;
                    s.stuck = false;
                    s.asleep = false;
                }
                Ok(e)
            }
            "game-chip-in" => {
                let mine = json!({ "cpuMillis": p["cpuMillis"], "memory": p["memory"] });
                w.chips.retain(|c| c["server"] != p["server"]);
                if p["memory"].as_u64().unwrap_or(0) > 0 {
                    w.chips.push(json!({ "server": p["server"], "name": "craft", "owner": "sam", "running": true, "mine": mine, "chipped": mine }));
                }
                Ok(json!({ "server": p["server"], "running": true, "stopped": false, "mine": mine, "chipped": mine }))
            }
            _ => Err(format!("{op}: not the walk's")),
        }
    }

    fn ask(&self, carrier: &[u8; 32], ask: &Value, _: Duration) -> Result<Value, String> {
        if *carrier != HOME {
            return Err("not the walk's box".into());
        }
        if ask["req"]["do"] == "stop" && SLOW.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1500));
        }
        let mut w = world();
        let node = ask["node"].as_str().unwrap_or_default().to_string();
        // where a server moves to, its game still on its way there
        if node.starts_with("arriving.") {
            return Ok(json!({ "vm": true, "spec": true, "status": { "status": "installing" }, "arrival": "installing", "arrived": false }));
        }
        // the box's own rule for who may ask what
        if node == "craft.sam" {
            let place = if MANAGER.load(Ordering::SeqCst) { Place::Manager } else { Place::Player };
            let action = commonty_storage_net::game::needs(ask).ok_or("not something a server is asked")?;
            if !commonty_accounts_guests::access::may(place, action) {
                return Err("only the server's owner and managers may".into());
            }
        }
        let s = w.boxes.get_mut(&node).ok_or("no game server by that node on this box")?;
        if !s.vm && ask["req"].is_object() && ask["req"]["do"] != "status" {
            return Err(if s.asleep { "the server is asleep" } else { "the server is not running" }.into());
        }
        // the box's own answers for one that has not come up
        if s.stuck && ask["req"].is_object() {
            return match ask["req"]["do"].as_str() {
                Some("status") => Ok(json!({ "vm": true, "spec": false, "status": null, "want_running": true, "asleep": false, "silent": 312, "game": s.game })),
                Some("console") => Ok(json!({ "lines": [[0, "[\u{1b}[0;1;31mFAILED\u{1b}[0m] Failed to mount /home."], [1, "You are in emergency mode."]], "next": 2, "boot": true })),
                _ => Err("the server has not come up yet".into()),
            };
        }
        if let Some(v) = ask.get("box") {
            return match v["do"].as_str() {
                Some("configure") => {
                    if let Some(m) = v["settings"]["settings"].as_object() {
                        for (k, x) in m {
                            s.settings[k] = x.clone();
                        }
                    }
                    Ok(shown(s))
                }
                Some("settings") => Ok(shown(s)),
                Some("now") => {
                    let busy = BUSY.load(Ordering::SeqCst);
                    Ok(json!({ "running": s.vm, "cpu": if busy { 0.97 } else { 0.21 }, "cpuMillis": 2000, "since": 1_797_000_000u64,
                        "memory": { "used": if busy { 4080u64 << 20 } else { 2200 << 20 }, "total": 4096u64 << 20 }, "home": { "used": 5u64 << 30, "total": 12u64 << 30 } }))
                }
                Some("plan") if s.plan.is_some() => Ok(json!(s.plan)),
                Some("plan-set") if s.plan.is_some() => {
                    s.plan = Some(v["plan"].clone());
                    Ok(json!(s.plan))
                }
                Some("backups") => Ok(json!({ "backups": [{ "save": 3, "at": 1_797_000_000, "bytes": if node == "county.david" { 3_200_000_000u64 } else { 14 }, "files": 1,
                    "final": !s.vm, "sha256": "d7b525882843eae716519f1daeb7644db26c8072b7e6c170897a37eff969d43b" }] })),
                Some("backup-get") => Ok(json!({ "save": v["save"], "offset": 0, "total": 14, "end": true, "bytes_b64": "UEsFBndhbGsgd29ybGQ=" })),
                Some("rebuild") if s.old => {
                    s.old = false;
                    Ok(json!({ "rebuilding": true }))
                }
                Some("backup-put") => Ok(json!({ "save": 9, "files": 1 })),
                _ => Err("not something a server is asked".into()),
            };
        }
        let req = &ask["req"];
        Ok(match req["do"].as_str().unwrap_or_default() {
            "stop" if SILENT.load(Ordering::SeqCst) => return Err("its box did not answer".into()),
            "stop" => {
                s.failed = false;
                json!({ "status": { "status": "stopped" }, "itself": !CUT.load(Ordering::SeqCst) })
            }
            "status" if s.failed => json!({ "vm": true, "spec": true, "status": { "status": "failed", "why": "the game exited (exit status: 1), 3 times" }, "want_running": true, "asleep": false, "game": s.game }),
            "status" if MUTE.load(Ordering::SeqCst) => return Err("its box did not answer".into()),
            "start" => json!({ "status": { "status": "starting" } }),
            "status" if !s.vm => json!({ "vm": false, "spec": false, "status": null, "want_running": s.asleep, "asleep": s.asleep, "game": s.game }),
            "status" => json!({ "vm": true, "spec": true, "status": { "status": "running" }, "want_running": true, "asleep": false, "game": s.game, "renew": s.old && node != "county.david", "planned": s.plan.as_ref().map(planned) }),
            // a game that does not say who is on
            "players" if node == "quiet.david" && COUNTED.load(Ordering::SeqCst) => json!({ "players": ["ana"], "on": 3 }),
            "players" if node == "quiet.david" => json!({ "players": null }),
            "players" => json!({ "players": s.players }),
            "mods" if s.old => return Err("this game takes no mods".into()),
            "mods" => json!({ "mods": s.mods, "build": "520140", "pieces": true, "files": true, "ids": true, "updates": true }),
            "console" => {
                let after = req["after"].as_u64().unwrap_or(0) as usize;
                json!({ "lines": s.console.iter().enumerate().skip(after).map(|(n, l)| json!([n, l])).collect::<Vec<_>>(), "next": s.console.len() })
            }
            "command" => {
                s.console.push(format!("> {}", req["line"].as_str().unwrap_or_default()));
                json!({ "answer": "" })
            }
            "kick" | "ban" => {
                let name = req["name"].as_str().unwrap_or_default();
                s.players.retain(|p| p != name);
                json!({ "answer": "" })
            }
            "mod-install" => {
                s.mods.push(json!({ "name": req["name"], "on": true }));
                json!({ "installed": true, "restart": true })
            }
            // it comes in pieces; the last says the whole's hash
            "mod-write" => {
                // one laid in its folder by hand is asked about
                if req["end"] == true && req["name"] == "Laid.pak" && req["over"] != true {
                    return Err(format!("Laid.pak {}", commonty_games_core::catalogue::NOT_OURS));
                }
                if req["end"] == true {
                    let file = req["name"].as_str().unwrap_or_default();
                    // Vintage Story's stay as they are
                    let name = if file.starts_with("carryon_") { file } else { file.trim_end_matches(".zip") };
                    s.mods.retain(|m| m["name"] != name && !req["instead"].as_array().is_some_and(|i| i.contains(&m["name"])));
                    s.mods.push(json!({ "name": name, "on": true, "version": match name { "SML" => Some("3.12.1"), "SmartFoundations" => Some("35.1.8"), _ => None } }));
                }
                json!({ "restart": true })
            }
            "mod-sums" => json!({ "sums": {} }),
            "mod-order" => {
                let names = req["names"].as_array().cloned().unwrap_or_default();
                s.mods.sort_by_key(|m| names.iter().position(|n| *n == m["name"]));
                json!({ "restart": true })
            }
            "mod-id" => {
                let names: Vec<Value> = req["names"].as_array().into_iter().flatten().map(|n| json!({ "name": n, "on": true })).collect();
                let mut m = json!({ "name": req["mod"], "title": req["title"], "on": true });
                if names.len() > 1 { m["parts"] = json!(names); }
                s.mods.push(m);
                json!({ "restart": true })
            }
            "mod-switch" => {
                if let Some((id, part)) = req["name"].as_str().and_then(|n| n.split_once('/')) {
                    for p in s.mods.iter_mut().filter(|m| m["name"] == id).flat_map(|m| m["parts"].as_array_mut().into_iter().flatten()).filter(|p| p["name"] == part) {
                        p["on"] = req["on"].clone();
                    }
                }
                for m in s.mods.iter_mut().filter(|m| m["name"] == req["name"]) {
                    m["on"] = req["on"].clone();
                }
                json!({ "restart": true })
            }
            "save" => json!({ "save": 4, "files": 1 }),
            "rollback" => json!({ "before": 5, "files": 1 }),
            "mod-remove" => {
                s.mods.retain(|m| m["name"] != req["name"]);
                json!({ "restart": true })
            }
            _ => return Err("not something a server is asked".into()),
        })
    }

    fn invited(&self) -> Vec<Invited> {
        let place = if MANAGER.load(Ordering::SeqCst) { Place::Manager } else { Place::Player };
        let craft = Invited { node: "craft.sam".into(), name: "craft".into(), owner: "sam".into(), owner_key: SAM, carrier: HOME, thing: commonty_accounts_guests::game_thing(&SAM, "craft"), place };
        if AGREED.load(Ordering::SeqCst) { vec![craft, harbor()] } else { vec![craft] }
    }

    // kim is no friend: asked about first
    fn offers(&self) -> Vec<Invited> {
        if AGREED.load(Ordering::SeqCst) { vec![] } else { vec![harbor()] }
    }

    fn agree(&self, _: &str) -> Result<(), String> {
        AGREED.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn blocked(&self) -> Vec<[u8; 32]> {
        if crate::walk_people::blocked("sam") { vec![SAM] } else { vec![] }
    }

    fn players_of(&self, thing: &str) -> Vec<(String, String, bool)> {
        if thing.ends_with(":midgard") {
            let names = self.members();
            let added = world().added.iter().map(|k| (hex::encode(k), names.get(&hex::encode(k)).cloned().unwrap_or_default(), false)).collect::<Vec<_>>();
            [vec![("g-sam".into(), "Sam".into(), true), (hex::encode(ANA), "ana".into(), false)], added].concat()
        } else {
            vec![]
        }
    }

    fn names(&self) -> BTreeMap<String, String> {
        [(hex::encode(ANA), "ana".to_string()), (hex::encode(SAM), "sam".to_string())].into()
    }

    fn members(&self) -> BTreeMap<String, String> {
        let mut m = self.names();
        m.insert(hex::encode([9u8; 32]), "kim".into());
        // walk_people.rs's cleo
        m.insert("cc".repeat(32), "cleo".into());
        m
    }

    fn invites(&self, thing: &str) -> Option<Value> {
        if !there(thing) {
            return None;
        }
        let body = json!({ "thing": "walk", "version": 1, "managers": [], "invited": [hex::encode(ANA)] }).to_string();
        Some(json!({ "body": body, "by": hex::encode(SAM), "sig": "00" }))
    }

    fn change_invites(&self, _: &str, who: [u8; 32], stand: commonty_app_device::invites::Stand) -> Result<(), String> {
        let added = &mut world().added;
        added.retain(|k| *k != who);
        added.extend((stand == commonty_app_device::invites::Stand::Invited && who != ANA).then_some(who));
        Ok(())
    }

    fn poke(&self, address: &str, _: u16) -> Result<(), String> {
        let mut w = world();
        let s = w.boxes.get_mut(address.trim_end_matches(".internal")).ok_or("that server is not on a network this device is on")?;
        if s.asleep {
            s.asleep = false;
            s.vm = true;
        }
        Ok(())
    }

    fn ssh_key(&self) -> Result<String, String> {
        Ok("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri".into())
    }

    fn rebuilds(&self) -> bool { true }
    fn dropped(&self) -> Vec<std::path::PathBuf> { std::mem::take(&mut world().dropped) }
    fn ask_first(&self, _: &str, paths: Vec<std::path::PathBuf>) { world().dropped = paths; }
    fn asked(&self, _: &str) -> Vec<std::path::PathBuf> { self.dropped() }
    fn steam_item(&self, _: &str) -> Result<Vec<u8>, String> {
        Ok(json!({ "response": { "publishedfiledetails": [{ "result": 1, "consumer_app_id": 108600, "title": "Better Towing", "description": "Mod ID: BetterTowing\nMod ID: BetterTowingTrailers" }] } }).to_string().into_bytes())
    }

    fn mods_share(&self, _: &str) -> Result<Vec<u8>, String> {
        Ok(br#"{"key":"0190a1b2-0000-7000-8000-000000000001"}"#.to_vec())
    }

    fn mods_get(&self, url: &str) -> Result<Vec<u8>, String> {
        // ficsit.app's answers, two mods of them
        if url.starts_with("https://api.ficsit.app/v2/query?") {
            let mods = |r: &str, name: &str, version: &str, needs: Value| json!({ "mod_reference": r, "name": name, "short_description": "Build faster", "downloads": 9, "versions": [{
                "version": version, "game_version": ">=520140", "stability": "release", "dependencies": needs,
                "targets": [{ "targetName": "LinuxServer", "link": format!("/v1/version/{r}/LinuxServer/download"), "size": 9, "hash": "382af7c842531159b052bdbae2f57c4092574ad9c98d6eda9a9a67a82b87d7e9" }] }] });
            let all = [mods("SML", "Satisfactory Mod Loader", "3.12.1", json!([])), mods("SmartFoundations", "Smart!", "35.1.8", json!([{ "mod_reference": "SML", "condition": "^3.12.1", "optional": false }]))];
            return Ok(json!({ "data": { "getMods": { "mods": all } } }).to_string().into_bytes());
        }
        if url.starts_with("https://api.ficsit.app/v1/version/") {
            return Ok(b"PK a mod".to_vec());
        }
        // Vintage Story's own mod site, one mod of it
        if url.starts_with("https://mods.vintagestory.at/api/mods?") {
            return Ok(json!({ "statuscode": "200", "mods": [{ "modid": 890, "name": "Carry On", "summary": "Carry chests", "downloads": 9, "type": "mod", "side": "both" }] }).to_string().into_bytes());
        }
        if url.starts_with("https://mods.vintagestory.at/api/mod/") {
            let r = ["1.10.0", "1.9.0"].map(|v| json!({ "mainfile": format!("https://mods.vintagestory.at/download/1/carryon_{v}.zip"), "filename": format!("carryon_{v}.zip"), "modversion": v, "tags": ["1.21.0"] }));
            return Ok(json!({ "statuscode": "200", "mod": { "modid": 890, "name": "Carry On", "releases": r } }).to_string().into_bytes());
        }
        if url.starts_with("https://mods.vintagestory.at/download/") {
            return Ok(b"PK a mod".to_vec());
        }
        if url.contains("/api/cyberstorm/listing/") {
            return Ok(json!({ "results": [
                { "namespace": "denikson", "name": "BepInExPack_Valheim", "description": "BepInEx pack", "download_count": 9 },
                { "namespace": "ValheimModding", "name": "Jotunn", "description": "The Valheim library", "download_count": 8 },
            ] }).to_string().into_bytes());
        }
        if url.contains("/api/experimental/package/") {
            let name = url.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
            return Ok(json!({ "namespace": "walk", "name": name, "full_name": format!("walk-{name}"), "latest": {
                "version_number": "1.0.0", "download_url": format!("https://thunderstore.io/package/download/walk/{name}/1.0.0/"), "dependencies": [] } })
                .to_string().into_bytes());
        }
        if url.starts_with("https://thunderstore.io/package/download/") {
            return Ok(b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0".to_vec());
        }
        Err("the walk reaches no mod source".into())
    }

    fn kept(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }

    fn keep(&self, _: &[u8]) {}

    fn here(&self) -> Option<u64> {
        Some(0)
    }

    fn store_read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(world().store.get(path).and_then(|l| l.last()).map(|(_, b)| b.clone()))
    }

    fn store_write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        put(&mut world(), path, bytes.to_vec());
        Ok(())
    }

    fn store_put(&self, path: &str, file: &std::path::Path) -> Result<String, String> {
        let b = std::fs::read(file).map_err(|e| e.to_string())?;
        Ok(put(&mut world(), path, b))
    }

    fn store_versions(&self, path: &str) -> Result<Vec<String>, String> {
        Ok(world().store.get(path).map(|l| l.iter().rev().map(|(v, _)| v.clone()).collect()).unwrap_or_default())
    }

    fn store_history(&self, path: &str) -> Result<Vec<(String, u64, u64)>, String> {
        Ok(self.store_versions(path)?.into_iter().map(|v| (v, 0, 0)).collect())
    }

    fn store_piece(&self, path: &str, version: &str, offset: u64, len: usize) -> Result<(Vec<u8>, u64), String> {
        let w = world();
        let b = w.store.get(path).and_then(|l| l.iter().find(|(v, _)| v == version)).map(|(_, b)| b).ok_or("no such version")?;
        let from = (offset as usize).min(b.len());
        Ok((b[from..(from + len).min(b.len())].to_vec(), b.len() as u64))
    }

    fn store_list(&self, prefix: &str) -> Vec<String> {
        world().store.keys().filter(|k| k.starts_with(prefix)).cloned().collect()
    }

    fn scratch(&self) -> Result<PathBuf, String> {
        let d = std::env::temp_dir().join(format!("commonty-walk-games-{}", std::process::id()));
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        Ok(d)
    }

    fn now(&self) -> u64 {
        crate::device::now()
    }

    fn later(&self, f: Box<dyn FnOnce() + Send>) {
        f();
    }

    fn sleep(&self, _: Duration) {}
}

/// The walk's and the other UI tests' covers, made here so none reaches Steam: a picture
/// for every store id, so the covers fade in over the games' name tiles.
pub fn cover(path: &str) -> Result<(Vec<u8>, &'static str, bool), String> {
    let id = crate::games_covers::store_id(path).ok_or("no such cover")?;
    // the game's name on it, as a real cover has
    let name = commonty_games_core::catalogue::bundled().games.iter().find(|g| g.steam.game == Some(id)).map(|g| g.name.replace('&', "&amp;").replace('<', "&lt;")).unwrap_or_default();
    let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='600' height='900'><rect width='600' height='900' fill='#{:06x}'/><text x='40' y='860' font-size='44' fill='#fff'>{name}</text></svg>", id.wrapping_mul(2654435761) & 0x7f7f7f);
    Ok((svg.into_bytes(), "image/svg+xml", true))
}

fn games_of_walk() -> &'static Games {
    static G: OnceLock<Games> = OnceLock::new();
    G.get_or_init(Games::default)
}

/// Gus on Midgard: on, on his way off, or off
static GUS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The guests command as the walk's member sees it: one guest, Sam's friend
/// Gus, on Midgard, and a made-up link for each invite
pub fn guests(action: &Value) -> Result<Value, String> {
    let gus = || json!([{ "id": "6775730000000000000000000000000000000000000000000000000000000000", "name": "Gus", "username": "gus", "guest": true }]);
    match action["do"].as_str() {
        Some("invite") => {
            let mut w = world();
            w.invites += 1;
            Ok(json!({ "link": format!("https://commonty.org/guest#WALK0-{:05}", w.invites) }))
        }
        Some("server") => {
            let status = Stand.ask(&HOME, &json!({ "node": "craft.sam", "req": { "do": "status" } }), Duration::ZERO).ok();
            Ok(json!({ "thing": action["thing"], "name": "craft", "owner": "sam", "address": "craft.sam.internal", "online": ["sam"], "mods": [],
                "state": commonty_app_games::games::guests_state(status.as_ref()), "up": status.is_some_and(|v| v["vm"] == true) }))
        }
        // taken off, he stays on the page until the box has heard (`gamesHeard`)
        Some(what @ ("list" | "revoke" | "told")) => {
            if what == "revoke" { GUS.store(1, Ordering::SeqCst); }
            let mut all = gus();
            match GUS.load(Ordering::SeqCst) {
                0 => {}
                1 => all[0]["leaving"] = json!(true),
                _ => all = json!([]),
            }
            Ok(json!({ "guests": if action.to_string().contains("midgard") { all } else { json!([]) } }))
        }
        // what a guest's own app asks: the servers they reach, and one's page
        Some("servers") => Ok(json!({ "servers": [guests_craft()] })),
        _ => Err("not a guest step".into()),
    }
}

fn guests_craft() -> Value {
    json!({ "thing": commonty_accounts_guests::game_thing(&SAM, "craft"), "name": "craft", "owner": "sam", "address": "craft.sam.internal" })
}

/// The private network's switch, off until someone turns it on
pub fn network(action: &Value) -> Result<Value, String> {
    static ON: AtomicBool = AtomicBool::new(false);
    if action["do"] == "system" {
        ON.store(action["on"] == true, Ordering::SeqCst);
    }
    let node = |name: &str, n: u8, hosted: bool, connected: bool| {
        json!({ "name": format!("{name}.internal"), "hosted": hosted, "connected": connected, "v4": format!("100.64.0.{n}"), "v6": format!("fd7a:115c:a1e0::{n}") })
    };
    Ok(json!({ "networks": [
            { "label": "david", "kind": "member", "me": "laptop.david", "v4": "100.64.0.1", "v6": "fd7a:115c:a1e0::1", "joined": "app",
              "nodes": [node("dev.david", 2, true, true), node("desktop.david", 3, false, false)] },
            { "label": "Acme", "kind": "org", "me": "laptop.david", "v4": "100.64.0.1", "v6": "fd7a:115c:a1e0::a1", "joined": "app",
              "nodes": [node("staging.acme", 4, true, false)] }],
        "forwards": [{ "local": 41001, "name": "dev.david.internal", "port": 5432, "state": "up" }],
        "system": ON.load(Ordering::SeqCst), "systemOffered": true }))
}

pub fn games(action: &Value) -> Result<Value, String> {
    games_of_walk().handle(Arc::new(Stand), action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_walks_servers_answer() {
        // an invited server's game is its box's word, heard behind the first list
        games(&json!({ "do": "servers" })).unwrap();
        let l = games(&json!({ "do": "servers" })).unwrap();
        assert_eq!(l["mine"][0]["name"], "midgard");
        assert_eq!(l["mine"][0]["state"]["state"], "running");
        assert_eq!(l["invited"][0]["id"], "craft.sam");
        assert_eq!(l["invited"][0]["game"], "minecraft");
        let p = games(&json!({ "do": "server", "id": "00000000000000a1" })).unwrap();
        assert_eq!((p["address"].as_str().unwrap(), p["port"].as_u64().unwrap()), ("midgard.david.internal", 2456));
        assert_eq!(p["online"], json!(["ana"]));
        assert_eq!(p["chips"]["list"][0]["name"], "ana");
        assert!(p["secrets"].is_array(), "the owner sees the server's passwords");
        let craft = games(&json!({ "do": "server", "id": "craft.sam" })).unwrap();
        assert!(craft["secrets"].is_null() && craft["can"]["console"] == false && craft["can"]["chipIn"] == true);
        // Midgard's kept worlds, and the deleted server's beside them
        assert_eq!(p["worlds"]["kept"].as_array().unwrap().len(), 2, "{}", p["worlds"]);
        assert_eq!(p["worlds"]["others"][0]["name"], "oldworld");
        assert_eq!(p["backups"][0]["save"], 3);
        // Back up now: the box's newest taken in once
        games(&json!({ "do": "backupNow", "id": "00000000000000a1" })).unwrap();
        let p = games(&json!({ "do": "server", "id": "00000000000000a1" })).unwrap();
        assert_eq!(p["worlds"]["kept"].as_array().unwrap().len(), 3, "{}", p["worlds"]);
        games(&json!({ "do": "backupNow", "id": "00000000000000a1" })).unwrap();
        assert_eq!(games(&json!({ "do": "server", "id": "00000000000000a1" })).unwrap()["worlds"]["kept"].as_array().unwrap().len(), 3);
        let v = p["worlds"]["others"][0]["worlds"][0]["version"].clone();
        games(&json!({ "do": "rollBack", "id": "00000000000000a1", "version": v, "from": "00000000000000b2" })).unwrap();
        assert_eq!(games(&json!({ "do": "server", "id": "00000000000000a1" })).unwrap()["rollFailed"], Value::Null);
        let s = games(&json!({ "do": "create", "game": "terraria", "settings": {} })).unwrap();
        let name = s["name"].as_str().unwrap();
        assert!(name.starts_with("terraria-") && name.len() == "terraria-".len() + 6, "{name}");
        let full = games(&json!({ "do": "server", "id": s["id"] })).unwrap();
        // made just now, it is under way (pending "create"), so it is said to be starting
        assert_eq!(full["state"]["state"], "starting", "{full}");
        assert_eq!((full["address"].as_str().unwrap(), full["port"].as_u64().unwrap()), (format!("{name}.david.internal").as_str(), 7777));
        let c = games(&json!({ "do": "console", "id": "00000000000000a1", "after": 0 })).unwrap();
        assert_eq!(c["lines"].as_array().unwrap().len(), 2);
        // a server made elsewhere is listed at once: GameNeverHeard waits for no minute
        let listed = || games(&json!({ "do": "servers" })).unwrap()["mine"].as_array().unwrap().iter().any(|g| g["name"] == "quiet");
        assert!(!listed());
        set(&json!({ "gamesQuiet": true }));
        assert!(listed());
    }
}
