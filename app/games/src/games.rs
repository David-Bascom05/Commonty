//! Game servers in the app (docs/design/games.md, The Games screen): the
//! window's `games` command. The member's own servers are the controller's
//! `games` list; the servers they are invited to are the game networks this
//! device is on, from the network records it holds; each server's live
//! state, players, mods and settings are its box's word over
//! `commonty/game/1` (compute.md, Interfaces for other services). The
//! screen is drawn from what was last heard, kept on the device, and asking
//! again runs behind it: nothing on the screen waits on the network. Where
//! the words come from is a `Source`: the device's own (`Live`), or the
//! walk's stand-in (walk_games.rs).
#[allow(unused_imports)]
use commonty_app_computers::prelude::*;
use base64::Engine;
use commonty_games_core::access::{may, Action, Place};
use commonty_games_core::catalogue::{bundled, Catalogue, Game, ModSource};
use commonty_games_core::state::{word, Status, Word};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const GIB: u64 = 1 << 30;
/// the copy of the last answers kept on the device, per account
pub const KEPT: &str = "games.json";
/// a server's page asks its box again after this long
const LIVE_EVERY: u64 = 3;
/// My servers asks each server's box at most this often
const STATUS_EVERY: u64 = 30;
/// a box's answer to a look at a server
const LOOK_WAIT: Duration = Duration::from_secs(8);
/// a box's answer to a change: a stop is the game's minute, then its world
const CHANGE_WAIT: Duration = Duration::from_secs(200);
/// how long the app keeps trying to give a new server its settings
const CONFIGURE_FOR: u64 = 900;
/// a mod's file, at most, in one ask (the ask is at most 8 MiB, in base64)
pub const MOD_MOST: usize = 6 << 20;
/// Join shows a server starting this long at most while it wakes
const JOINING_FOR: u64 = 300;

/// A game server this device's account is invited to, from the network
/// records: its node (`name.owner`), its owner's label and key, the box
/// that carries it, its thing (as invites name it) and the account's place
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invited {
    pub node: String,
    pub name: String,
    pub owner: String,
    pub owner_key: [u8; 32],
    pub carrier: [u8; 32],
    pub thing: String,
    pub place: Place,
}

/// Where the screen's words come from
pub trait Source: Send + Sync {
    /// the member signed in here: their name and account
    fn me(&self) -> Result<(String, [u8; 32]), String>;
    /// a call to the controller, signed by this device
    fn controller(&self, op: &str, payload: &Value) -> Result<Value, String>;
    /// one ask of the box `carrier` over commonty/game/1: its `ok`, or why not
    fn ask(&self, carrier: &[u8; 32], ask: &Value, wait: Duration) -> Result<Value, String>;
    /// the servers others invited this account to
    fn invited(&self) -> Vec<Invited>;
    /// who may join a server, by the records: account hex, name, guest or not
    fn players_of(&self, thing: &str) -> Vec<(String, String, bool)>;
    /// accounts' names, by hex
    fn names(&self) -> BTreeMap<String, String>;
    /// a server's invite list as its owner's device signed it, for a chip-in
    fn invites(&self, thing: &str) -> Option<Value>;
    /// the owner's invite list for server `name`, signed on this device
    fn sign_invites(&self, name: &str, invited: &[[u8; 32]], managers: &[[u8; 32]]) -> Result<(), String>;
    /// a packet to `address:port` over this device's network, which wakes an
    /// asleep server
    fn poke(&self, address: &str, port: u16) -> Result<(), String>;
    /// the SSH key a new server's first boot lets in, OpenSSH's one line
    fn ssh_key(&self) -> Result<String, String>;
    /// a GET from a mod source (commonty_games_mods::fetch)
    fn mods_get(&self, url: &str) -> Result<Vec<u8>, String>;
    /// the folder the last answers are kept in; None: kept in memory only
    fn dir(&self) -> Option<PathBuf>;
    /// the member's storage (games_worlds.rs): a file, or None
    fn store_read(&self, path: &str) -> Result<Option<Vec<u8>>, String>;
    fn store_write(&self, path: &str, bytes: &[u8]) -> Result<(), String>;
    /// a file on this device saved as `path`'s newest version: its id
    fn store_put(&self, path: &str, file: &std::path::Path) -> Result<String, String>;
    /// `path`'s versions, newest first, those deleted left out
    fn store_versions(&self, path: &str) -> Result<Vec<String>, String>;
    /// the same with when each was saved and its size: (id, time, bytes)
    fn store_history(&self, path: &str) -> Result<Vec<(String, u64, u64)>, String>;
    /// up to `len` bytes of one version from `offset`, and its size
    fn store_piece(&self, path: &str, version: &str, offset: u64, len: usize) -> Result<(Vec<u8>, u64), String>;
    /// the names under a folder
    fn store_list(&self, prefix: &str) -> Vec<String>;
    /// a folder on this device for a backup on its way
    fn scratch(&self) -> Result<PathBuf, String>;
    fn now(&self) -> u64;
    /// work behind the screen
    fn later(&self, f: Box<dyn FnOnce() + Send>);
    fn sleep(&self, d: Duration);
}

/// What one box said of one server, when
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Heard {
    pub at: u64,
    #[serde(default)]
    pub status: Value,
    #[serde(default)]
    pub players: Value,
    #[serde(default)]
    pub mods: Value,
    #[serde(default)]
    pub settings: Value,
    /// the backups its box holds
    #[serde(default)]
    pub backups: Value,
    /// the worlds kept in storage (games_worlds.rs)
    #[serde(default)]
    pub worlds: Value,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    who: String,
    list: Option<Value>,
    #[serde(default)]
    heard: BTreeMap<String, Heard>,
    #[serde(default)]
    moves: BTreeMap<String, Move>,
    #[serde(default)]
    put: BTreeMap<String, u64>,
}

/// A server on its way to another box, until its world is put there; kept on
/// the device so it is finished after the app was closed, and so the new
/// box's empty world is never taken as the server's newest
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Move {
    /// the box it leaves
    pub from: String,
    /// storage's version of the world to put back; None: it had none
    pub version: Option<String>,
    /// its settings as the box it leaves had them (no passwords)
    pub settings: Value,
    /// when it was asked
    #[serde(default)]
    pub at: u64,
}

#[derive(Default)]
struct State {
    who: String,
    put: BTreeMap<String, u64>,
    loaded: bool,
    /// the controller's `games` answer, and when it was asked
    list: Option<Value>,
    asked: Option<u64>,
    wait: u64,
    failed: Option<String>,
    changed: u64,
    listing: bool,
    heard: BTreeMap<String, Heard>,
    looking: BTreeSet<String>,
    joining: BTreeMap<String, u64>,
    // a new server's settings, until its box has them (memory only: the
    // form may carry a password)
    configuring: BTreeMap<String, (u64, Value)>,
    // backups taken into storage: a pass under way, when the last ended,
    // and why a server's last was not taken
    taking: bool,
    passed: u64,
    took: BTreeMap<String, String>,
    // a roll back under way, or why the last failed
    rolling: BTreeMap<String, Option<String>>,
    moves: BTreeMap<String, Move>,
}

/// The screen's state for one source
#[derive(Default)]
pub struct Games {
    state: Mutex<State>,
}

fn catalogue() -> &'static Catalogue {
    static C: OnceLock<Catalogue> = OnceLock::new();
    C.get_or_init(bundled)
}

fn label(s: &str) -> String {
    commonty_control_worker::compute::label(s)
}

/// A server's id on the screen: the controller's for one's own, its node
/// (`name.owner`, never 16 hex digits) for one invited to
fn is_node(id: &str) -> bool {
    id.contains('.')
}

/// The disk a server is made with, in GiB: room for the game twice over (an
/// update beside the old files) and its worlds, beside the system's quarter
/// (8 to 32 GiB, as the controller splits it)
pub fn disk_gib(g: &Game) -> u64 {
    let game = g.disk_bytes.unwrap_or(4 * GIB).div_ceil(GIB);
    let home = (game * 2 + 4).max(8);
    let mut total = 16;
    while total - (total / 4).clamp(8, 32) < home {
        total += 1;
    }
    total
}

/// The controller's ask for a new server of `g` (games.rs's GameAsk)
pub fn create_ask(id: &str, name: &str, g: &Game, place: &str, key: &str) -> Value {
    json!({
        "id": id, "name": name, "game": g.id,
        "cpuMillis": u64::from(g.cores.max(1)) * 1000,
        "memory": u64::from(g.memory_mib.max(512)) << 20,
        "disk": disk_gib(g) * GIB,
        "where": if place == "mine" { "myHardwareOnly" } else { "any" },
        "sshKeys": [key],
    })
}

/// A network name for a new server of game `g` none of `taken` has
pub fn new_name(g: &Game, taken: &BTreeSet<String>) -> String {
    let mut base = label(&g.id);
    base.truncate(34);
    while base.ends_with('-') {
        base.pop();
    }
    if base.is_empty() {
        base = "server".into();
    }
    (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|n| !taken.contains(n)).unwrap_or(base)
}

/// The settings the box keeps (commonty_games_core::spec::Settings), from
/// the page's form: its values, auto-stop and the backup interval
pub fn settings_ask(game: &str, a: &Value) -> Result<Value, String> {
    let mut values = serde_json::Map::new();
    for (k, v) in a["settings"].as_object().into_iter().flatten() {
        let v = match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => (if *b { "1" } else { "0" }).into(),
            _ => continue,
        };
        values.insert(k.clone(), json!(v));
    }
    let mins = |k: &str| a[k].as_f64().filter(|m| m.is_finite() && *m > 0.0).map(|m| (m * 60.0).round() as u64);
    let s = json!({
        "game": { "catalogue": game },
        "settings": values,
        "update_on_start": a["updateOnStart"] == true,
        "auto_stop": a["autoStop"].as_bool(),
        "auto_stop_after_secs": mins("autoStopMins"),
        "backup_every_secs": mins("backupMins"),
    });
    serde_json::from_value::<commonty_games_core::spec::Settings>(s.clone()).map_err(|e| e.to_string())?;
    Ok(s)
}

/// The port a game is joined on: the one its settings set, else the
/// catalogue's (SERVER_PORT first)
pub fn port(g: &Game, settings: &Value) -> u16 {
    let var = if g.ports.contains_key("SERVER_PORT") { Some("SERVER_PORT") } else { g.ports.keys().next().map(String::as_str) };
    let Some(var) = var else { return 0 };
    settings[var].as_str().and_then(|p| p.parse().ok()).filter(|p| *p != 0).unwrap_or(g.ports[var])
}

/// A server's state in a word for the page: the controller's word on its
/// VM, then its box's on the game; `joining` while a Join wakes it
pub fn state(c: Option<&Value>, heard: Option<&Heard>, joining: bool) -> Value {
    let out = |state: &str, label: &str, tone: &str, why: Option<String>| json!({ "state": state, "label": label, "tone": tone, "why": why });
    if let Some(c) = c {
        if c["purging"] == true {
            return out("purging", "deleting", "working", None);
        }
        if c["trashed"].as_u64().unwrap_or(0) != 0 {
            return out("trash", "deleted", "off", None);
        }
        let failed = c["failed"].as_str().unwrap_or("");
        if c["unmade"] == true || !failed.is_empty() {
            return out("failed", "failed", "broken", Some(failed.to_string()).filter(|f| !f.is_empty()));
        }
        match c["pending"].as_str() {
            Some("create" | "start" | "restore" | "restart" | "resize") => return out("starting", "starting", "working", None),
            Some("stop" | "delete") => return out("stopping", "stopping", "working", None),
            _ => {}
        }
        if c["running"] != true {
            return if joining { out("starting", "starting", "working", None) } else { out("stopped", "stopped", "off", None) };
        }
    }
    let Some(st) = heard.map(|h| &h.status).filter(|s| s.is_object()) else {
        return match c {
            Some(_) if joining => out("starting", "starting", "working", None),
            Some(_) => out("running", "running", "ok", None),
            None if joining => out("starting", "starting", "working", None),
            None => out("unknown", "not heard from", "off", heard.and_then(|h| h.error.clone())),
        };
    };
    let vm = st["vm"] == true;
    let asleep = st["asleep"] == true;
    let status: Option<Status> = serde_json::from_value(st["status"].clone()).ok();
    let want = st["want_running"] != false;
    let w = if asleep && joining {
        Word::Starting
    } else if asleep {
        Word::Asleep
    } else {
        word(want, vm, status.as_ref(), false)
    };
    let why = match &status {
        Some(Status::Failed { why }) => Some(why.clone()),
        _ => st["waiting"].as_str().map(String::from),
    };
    let tone = serde_json::to_value(w.tone()).ok().and_then(|t| t.as_str().map(String::from)).unwrap_or_default();
    let name = serde_json::to_value(w).ok().and_then(|t| t.as_str().map(String::from)).unwrap_or_default();
    out(&name, w.label(), &tone, why)
}

/// The page's new size as the controller takes it
pub fn resize_ask(id: &str, a: &Value) -> Result<Value, String> {
    let (Some(cores), Some(memory), Some(disk)) = (a["cores"].as_u64(), a["memoryMib"].as_u64(), a["diskGib"].as_u64()) else {
        return Err("how many cores, and how much memory and disk".into());
    };
    if !(1..=64).contains(&cores) || !(512..=524_288).contains(&memory) || !(9..=16_384).contains(&disk) {
        return Err("1 to 64 cores, memory from 512 MB, a disk from 9 GB".into());
    }
    Ok(json!({ "id": id, "do": "resize", "cpuMillis": cores * 1000, "memory": memory << 20, "disk": disk << 30 }))
}

/// What the member gave a server, and what was given in all, in MiB and cores
fn res(v: &Value) -> Value {
    json!({ "memory_mib": v["memory"].as_u64().unwrap_or(0) >> 20, "cores": v["cpuMillis"].as_u64().unwrap_or(0) as f64 / 1000.0 })
}

/// A controller's refusal as a person reads it: its words without the code
/// before them
pub fn plain(e: String) -> String {
    for code in ["no-box: ", "not-made: ", "not-changed: ", "not-chipped: "] {
        if let Some((_, words)) = e.split_once(code) {
            return words.to_string();
        }
    }
    e
}

/// Whether a start was refused because the server's own box cannot run it
fn box_cannot(e: &str) -> bool {
    use commonty_control_worker::games::{BOX_FULL, BOX_GONE};
    e.contains(BOX_FULL) || e.contains(BOX_GONE)
}

/// Why a server of `g` cannot be made now, when the controller's list says
/// no box the member may use has room for it; None when one has, or the list
/// does not say
pub fn no_room(list: &Value, g: &Game, place: &str) -> Option<String> {
    let mine = place == "mine";
    let boxes = list["fits"][if mine { "mine" } else { "any" }].as_array()?;
    let (cpu, memory) = (u64::from(g.cores.max(1)) * 1000, u64::from(g.memory_mib.max(512)) << 20);
    if boxes.iter().any(|b| b["cpuMillis"].as_u64().unwrap_or(0) >= cpu && b["memory"].as_u64().unwrap_or(0) >= memory) {
        return None;
    }
    let needs = format!("{} needs {} GB of memory and {} cores", g.name, (u64::from(g.memory_mib) * 10 / 1024) as f64 / 10.0, g.cores.max(1));
    let full = list["elsewhere"]["running"].as_u64().unwrap_or(0) >= list["elsewhere"]["most"].as_u64().unwrap_or(u64::MAX);
    Some(if mine {
        format!("None of your boxes has room: {needs}.")
    } else if full {
        format!("No box has room: {needs}, and you already have a server running on other people's boxes. Stop it, or run this on your own.")
    } else {
        format!("No box has room for it now: {needs}.")
    })
}

fn node_ask(node: &str, req: Value) -> Value {
    json!({ "node": node, "req": req })
}

fn box_ask(node: &str, verb: Value) -> Value {
    json!({ "node": node, "box": verb })
}

impl State {
    fn games(&self) -> Vec<Value> {
        self.list.as_ref().and_then(|l| l["games"].as_array().cloned()).unwrap_or_default()
    }

    fn mine(&self, id: &str) -> Option<Value> {
        self.games().into_iter().find(|g| g["id"] == id)
    }

    fn under_way(&self) -> bool {
        self.games().iter().any(|g| g["pending"].is_string() || g["purging"] == true)
    }

    /// whether the controller is due to be asked again, paced as the
    /// Computers list is (computers.rs, Paced)
    fn list_due(&self, now: u64) -> bool {
        use commonty_app_computers::computers::{BUSY_FOR, LIST_BUSY_EVERY, LIST_EVERY};
        let Some(at) = self.asked else { return true };
        let busy = self.under_way() && now < self.changed.saturating_add(BUSY_FOR);
        let every = if busy { LIST_BUSY_EVERY } else { self.wait.max(LIST_EVERY) };
        now >= at.saturating_add(every)
    }

    fn listed(&mut self, now: u64, answer: Result<Value, String>) {
        use commonty_app_computers::computers::{LIST_EVERY, LIST_MOST_WAIT};
        self.asked = Some(now);
        match answer {
            Ok(l) => {
                self.wait = LIST_EVERY;
                self.failed = None;
                self.list = Some(l);
            }
            Err(e) => {
                self.wait = (self.wait.max(LIST_EVERY / 2) * 2).min(LIST_MOST_WAIT);
                self.failed = Some(e);
            }
        }
    }

    /// what a change answered is the list's newest word on that server
    fn changed(&mut self, now: u64, g: &Value) {
        self.changed = now;
        if let Some(all) = self.list.as_mut().and_then(|l| l["games"].as_array_mut()) {
            all.retain(|x| x["id"] != g["id"]);
            if g["purged"] != true {
                all.push(g.clone());
            }
        }
    }

    fn kept(&self) -> Kept {
        let mut heard = self.heard.clone();
        // the server's credentials stay in memory
        for h in heard.values_mut() {
            if let Some(o) = h.settings.as_object_mut() {
                o.remove("secrets");
            }
        }
        Kept { who: self.who.clone(), list: self.list.clone(), heard, moves: self.moves.clone(), put: self.put.clone() }
    }
}

/// A server as the screen knows it: its id, name, game, owner (None: the
/// member's own), node, box, place and the controller's entry if it is the
/// member's
pub struct Known {
    pub id: String,
    pub name: String,
    pub game: String,
    pub owner: Option<String>,
    pub node: String,
    pub carrier: Option<[u8; 32]>,
    pub place: Place,
    pub thing: String,
    pub entry: Option<Value>,
}

fn key32(hex_key: &str) -> Option<[u8; 32]> {
    hex::decode(hex_key).ok().and_then(|k| k.try_into().ok())
}

impl Games {
    fn st(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    // the account's last answers, read once, from the device's copy
    fn load(&self, src: &dyn Source, who: &str) {
        let mut st = self.st();
        if st.loaded && st.who == who {
            return;
        }
        *st = State { who: who.to_string(), loaded: true, ..State::default() };
        let kept: Option<Kept> = src.dir().and_then(|d| std::fs::read(d.join(KEPT)).ok()).and_then(|b| serde_json::from_slice(&b).ok());
        if let Some(k) = kept.filter(|k| k.who == who) {
            st.list = k.list;
            st.heard = k.heard;
            st.moves = k.moves;
            st.put = k.put;
        }
    }

    pub(crate) fn save(&self, src: &dyn Source) {
        let Some(dir) = src.dir() else { return };
        let kept = self.st().kept();
        if let Ok(b) = serde_json::to_vec(&kept) {
            let tmp = dir.join(format!("{KEPT}.new"));
            if std::fs::write(&tmp, b).is_ok() {
                let _ = std::fs::rename(&tmp, dir.join(KEPT));
            }
        }
    }

    /// Whether the controller offers Games to `who` (a box can run a game,
    /// or they have a server), as last heard, here or in the copy in `dir`:
    /// until it has said so, the app does not list Games
    pub fn offered(&self, dir: &std::path::Path, who: &str) -> bool {
        let said = |list: &Option<Value>| list.as_ref().is_some_and(|l| l["offered"] == true);
        {
            let st = self.st();
            if st.loaded && st.who == who {
                return said(&st.list);
            }
        }
        std::fs::read(dir.join(KEPT)).ok().and_then(|b| serde_json::from_slice::<Kept>(&b).ok()).is_some_and(|k| k.who == who && said(&k.list))
    }

    /// A server stopped outside its page: the controller's answer is the
    /// list's newest word on it
    pub fn stopped(&self, entry: &Value) {
        let at = self.st().asked.unwrap_or(0);
        self.st().changed(at, entry);
    }

    /// The member's servers that run, for Settings, Apps: id and name
    pub fn running(&self) -> Vec<Value> {
        self.st().games().iter().filter(|c| c["running"] == true && c["trashed"].as_u64().unwrap_or(0) == 0).map(|c| json!({ "id": c["id"], "name": c["name"] })).collect()
    }

    pub(crate) fn mods_heard(&self, id: &str) -> usize {
        self.st().heard.get(id).and_then(|h| h.mods["mods"].as_array().map(Vec::len)).unwrap_or(0)
    }

    pub(crate) fn settings_heard(&self, id: &str) -> Value {
        self.st().heard.get(id).map(|h| h.settings.clone()).unwrap_or_default()
    }

    pub(crate) fn move_of(&self, id: &str) -> Option<Move> {
        self.st().moves.get(id).cloned()
    }

    pub(crate) fn moving(&self) -> Vec<String> {
        self.st().moves.keys().cloned().collect()
    }

    // on this device and beside the server's worlds in storage
    pub(crate) fn set_move(&self, src: &dyn Source, id: &str, m: Option<Move>) -> Result<(), String> {
        if m.is_some() || !matches!(crate::games_worlds::read_move(src, id), Ok(None)) {
            let bytes = serde_json::to_vec(&m).map_err(|e| e.to_string())?;
            src.store_write(&crate::games_worlds::move_path(id), &bytes)?;
        }
        match m {
            Some(m) => self.st().moves.insert(id.to_string(), m),
            None => self.st().moves.remove(id),
        };
        self.save(src);
        Ok(())
    }

    // the move asked at `at` had its world put by this device: never again,
    // whether or not storage took the note's clearing
    pub(crate) fn move_put(&self, id: &str, at: u64) -> bool {
        self.st().put.get(id) == Some(&at)
    }

    pub(crate) fn note_put(&self, src: &dyn Source, id: &str, at: u64) {
        self.st().put.insert(id.to_string(), at);
        self.save(src);
    }

    pub(crate) fn heard_change(&self, src: &dyn Source, g: &Value) {
        self.st().changed(src.now(), g);
        self.save(src);
    }

    /// the controller's word on the list, asked now
    pub(crate) fn refresh_list(&self, src: &dyn Source) {
        let answer = src.controller("games", &Value::Null);
        self.st().listed(src.now(), answer);
        self.save(src);
    }

    /// the controller asked again behind the screen, when due
    fn list_later(&'static self, src: &Arc<dyn Source>) {
        let now = src.now();
        {
            let mut st = self.st();
            if st.listing || !st.list_due(now) {
                return;
            }
            st.listing = true;
        }
        let s = src.clone();
        src.later(Box::new(move || {
            let answer = s.controller("games", &Value::Null);
            {
                let mut st = self.st();
                st.listed(s.now(), answer);
                st.listing = false;
            }
            self.save(&*s);
        }));
    }

    pub fn known(&self, src: &dyn Source, id: &str) -> Result<Known, String> {
        let (me, account) = src.me()?;
        if is_node(id) {
            let inv = src.invited().into_iter().find(|i| i.node == id).ok_or("no server by that name you are invited to")?;
            let game = self.st().heard.get(id).and_then(|h| h.status["game"].as_str().map(String::from)).unwrap_or_default();
            return Ok(Known { id: id.into(), name: inv.name, game, owner: Some(inv.owner), node: inv.node, carrier: Some(inv.carrier), place: inv.place, thing: inv.thing, entry: None });
        }
        let c = self.st().mine(id).ok_or("no server of yours by that id")?;
        let name = c["name"].as_str().unwrap_or_default().to_string();
        Ok(Known {
            id: id.into(),
            node: format!("{name}.{}", label(&me)),
            thing: commonty_accounts_guests::game_thing(&account, &name),
            name,
            game: c["game"].as_str().unwrap_or_default().into(),
            owner: None,
            carrier: c["boxKey"].as_str().and_then(key32),
            place: Place::Owner,
            entry: Some(c),
        })
    }

    fn ask(&self, src: &dyn Source, k: &Known, ask: Value, wait: Duration) -> Result<Value, String> {
        let carrier = k.carrier.ok_or("its box is not known yet")?;
        src.ask(&carrier, &ask, wait)
    }

    /// what a server's box says of it now, asked behind the screen: its
    /// status, and on a page its players, mods and settings too
    fn look_later(&'static self, src: &Arc<dyn Source>, id: &str, page: bool) {
        let now = src.now();
        {
            let mut st = self.st();
            let every = if page { LIVE_EVERY } else { STATUS_EVERY };
            let fresh = st.heard.get(id).is_some_and(|h| now < h.at.saturating_add(every) && (!page || !h.players.is_null() || h.error.is_some()));
            if fresh || !st.looking.insert(id.to_string()) {
                return;
            }
        }
        let (s, id) = (src.clone(), id.to_string());
        src.later(Box::new(move || {
            let heard = self.look(&*s, &id, page);
            {
                let mut st = self.st();
                st.looking.remove(&id);
                if let Some(h) = heard {
                    let old = st.heard.remove(&id).unwrap_or_default();
                    // a look at the status alone keeps what the page heard
                    let h = if page { h } else { Heard { players: old.players, mods: old.mods, settings: old.settings, ..h } };
                    st.heard.insert(id.clone(), h);
                }
                // a Join is over once the server says it runs
                let running = st.heard.get(&id).is_some_and(|h| h.status["status"]["status"] == "running");
                let joined = st.joining.get(&id).is_some_and(|t| running || s.now() > t.saturating_add(JOINING_FOR));
                if joined {
                    st.joining.remove(&id);
                }
            }
            self.save(&*s);
        }));
    }

    fn look(&self, src: &dyn Source, id: &str, page: bool) -> Option<Heard> {
        let k = self.known(src, id).ok()?;
        let at = src.now();
        let status = match self.ask(src, &k, node_ask(&k.node, json!({ "do": "status" })), LOOK_WAIT) {
            Ok(s) => s,
            Err(e) => return Some(Heard { at, error: Some(e), ..Heard::default() }),
        };
        let mut h = Heard { at, status, ..Heard::default() };
        if !page {
            return Some(h);
        }
        let game = if k.game.is_empty() { h.status["game"].as_str().unwrap_or_default().to_string() } else { k.game.clone() };
        let up = h.status["vm"] == true && h.status["status"]["status"] == "running";
        if up {
            h.players = self.ask(src, &k, node_ask(&k.node, json!({ "do": "players" })), LOOK_WAIT).unwrap_or(Value::Null);
            if catalogue().game(&game).is_some_and(|g| g.mods.is_some()) {
                h.mods = self.ask(src, &k, node_ask(&k.node, json!({ "do": "mods" })), LOOK_WAIT).unwrap_or(Value::Null);
            }
        }
        if h.players.is_null() {
            h.players = json!({ "players": [] });
        }
        if may(k.place, Action::Settings) {
            h.settings = self.ask(src, &k, box_ask(&k.node, json!({ "do": "settings" })), LOOK_WAIT).unwrap_or(Value::Null);
        }
        if may(k.place, Action::Worlds) {
            h.backups = self.ask(src, &k, box_ask(&k.node, json!({ "do": "backups" })), LOOK_WAIT).unwrap_or(Value::Null);
        }
        if k.entry.is_some() {
            h.worlds = self.worlds_of(src, id).unwrap_or(Value::Null);
        }
        Some(h)
    }

    /// My servers: the member's own and those they are invited to
    fn servers(&'static self, src: &Arc<dyn Source>) -> Result<Value, String> {
        let (me, _) = src.me()?;
        self.load(&**src, &me);
        self.list_later(src);
        let invited = src.invited();
        let (mine, heard, joining, failed, listed, list) = {
            let st = self.st();
            (st.games(), st.heard.clone(), st.joining.clone(), st.failed.clone(), st.list.is_some(), st.list.clone().unwrap_or(Value::Null))
        };
        let short = |id: &str, name: &str, game: &str, owner: Option<&str>, c: Option<&Value>| {
            json!({ "id": id, "name": name, "game": game, "owner": owner, "state": state(c, heard.get(id), joining.contains_key(id)) })
        };
        let mine: Vec<Value> = mine.iter().filter(|c| c["trashed"].as_u64().unwrap_or(0) == 0)
            .map(|c| short(c["id"].as_str().unwrap_or_default(), c["name"].as_str().unwrap_or_default(), c["game"].as_str().unwrap_or_default(), None, Some(c)))
            .collect();
        let invited: Vec<Value> = invited.iter()
            .map(|i| short(&i.node, &i.name, heard.get(&i.node).and_then(|h| h.status["game"].as_str()).unwrap_or_default(), Some(&i.owner), None))
            .collect();
        for s in mine.iter().chain(&invited) {
            if s["state"]["state"] != "stopped" && s["state"]["state"] != "trash" {
                self.look_later(src, s["id"].as_str().unwrap_or_default(), false);
            }
        }
        let full = list["elsewhere"]["running"].as_u64().unwrap_or(0) >= list["elsewhere"]["most"].as_u64().unwrap_or(u64::MAX);
        Ok(json!({ "mine": mine, "invited": invited, "listed": listed, "failed": failed, "fits": list["fits"], "elsewhereFull": full }))
    }

    /// Why game `game` cannot be made now, anywhere and on the member's own
    /// boxes, as the controller's last list says: nothing is asked
    fn room(&self, src: &Arc<dyn Source>, game: &str) -> Value {
        if let Ok((me, _)) = src.me() {
            self.load(&**src, &me);
        }
        let st = self.st();
        let why = |place| st.list.as_ref().and_then(|l| catalogue().game(game).and_then(|g| no_room(l, g, place)));
        json!({ "any": why("any"), "mine": why("mine") })
    }

    /// A server's page, as last heard; its box asked again behind it
    fn server(&'static self, src: &Arc<dyn Source>, id: &str) -> Result<Value, String> {
        let (me, _) = src.me()?;
        self.load(&**src, &me);
        let k = self.known(&**src, id)?;
        self.look_later(src, id, true);
        let (heard, joining, list, rolling, took) = {
            let st = self.st();
            (st.heard.get(id).cloned().unwrap_or_default(), st.joining.contains_key(id), st.list.clone().unwrap_or(Value::Null), st.rolling.get(id).cloned(), st.took.get(id).cloned())
        };
        let mut p = page(&k, &heard, joining, &list, &src.names(), &src.players_of(&k.thing));
        p["rolling"] = json!(rolling.as_ref().is_some_and(Option::is_none));
        p["moving"] = json!(self.move_of(id).is_some());
        p["can"]["download"] = json!(cfg!(not(target_os = "android")));
        // a world from another host: the owner's, where it can be laid out
        let takes = crate::games_worlds::Uploads::of(p["game"].as_str().unwrap_or_default()).is_some();
        p["can"]["upload"] = json!(cfg!(not(target_os = "android")) && takes && p["owner"].is_null());
        p["rollFailed"] = json!(rolling.flatten());
        p["backupFailed"] = json!(took);
        Ok(p)
    }
}

/// A server's page from what is known of it
fn page(k: &Known, h: &Heard, joining: bool, list: &Value, names: &BTreeMap<String, String>, players: &[(String, String, bool)]) -> Value {
    let game = if k.game.is_empty() { h.status["game"].as_str().unwrap_or_default().to_string() } else { k.game.clone() };
    let g = catalogue().game(&game);
    let p = k.place;
    let form = &h.settings["settings"];
    let c = k.entry.as_ref();
    let chips = match c {
        Some(c) => json!({
            "total": res(&c["chipped"]),
            "list": c["chipIns"].as_array().into_iter().flatten().map(|x| {
                let who = x["account"].as_str().unwrap_or_default();
                let name = names.get(who).cloned().unwrap_or_else(|| who.chars().take(8).collect());
                json!({ "name": name, "memory_mib": x["memory"].as_u64().unwrap_or(0) >> 20, "cores": x["cpuMillis"].as_u64().unwrap_or(0) as f64 / 1000.0 })
            }).collect::<Vec<_>>(),
            "mine": false,
        }),
        None => {
            let given = list["chippedIn"].as_array().into_iter().flatten().find(|x| x["server"] == k.thing.as_str());
            json!({
                "total": given.map(|x| res(&x["chipped"])),
                "list": Value::Null,
                "mine": given.is_some_and(|x| x["mine"]["memory"].as_u64().unwrap_or(0) + x["mine"]["cpuMillis"].as_u64().unwrap_or(0) > 0),
                "given": given.map(|x| res(&x["mine"])),
            })
        }
    };
    let memory = c.and_then(|c| c["memory"].as_u64()).map(|m| m >> 20).or(g.map(|g| u64::from(g.memory_mib))).unwrap_or(0);
    let free = list["elsewhere"]["free"]["memory"].as_u64().unwrap_or(0) >> 20;
    let fits = c.is_none_or(|c| c["ours"] == true || free + (c["chipped"]["memory"].as_u64().unwrap_or(0) >> 20) >= memory);
    let address = match c {
        Some(c) => c["address"].as_str().map(String::from).unwrap_or_else(|| format!("{}.internal", k.node)),
        None => format!("{}.internal", k.node),
    };
    let online: Vec<Value> = h.players["players"].as_array().cloned().unwrap_or_default();
    json!({
        "id": k.id, "name": k.name, "thing": k.thing, "game": game, "owner": k.owner,
        "state": state(c, Some(h), joining),
        "address": address,
        "port": g.map(|g| port(g, form)).unwrap_or(0),
        "settings": form,
        "secrets": if may(p, Action::Secrets) { h.settings["secrets"].clone() } else { Value::Null },
        "autoStop": h.settings["auto_stop"]["enabled"].as_bool().unwrap_or(true),
        "autoStopMins": h.settings["auto_stop"]["after_secs"].as_u64().map(|s| s / 60).unwrap_or(15),
        "backupMins": h.settings["backup_every_secs"].as_u64().map(|s| s / 60).unwrap_or(15),
        "updateOnStart": h.settings["update_on_start"] == true,
        "configured": !h.settings.is_null() || h.status["waiting"].is_null(),
        "online": online,
        "invited": players.iter().map(|(id, name, guest)| json!({ "id": id, "name": name, "guest": guest })).collect::<Vec<_>>(),
        "mods": h.mods["mods"].as_array().cloned().unwrap_or_default(),
        "backups": h.backups["backups"].as_array().cloned().unwrap_or_default(),
        "worlds": if h.worlds.is_object() { h.worlds.clone() } else { json!({ "kept": [], "others": [] }) },
        "needs": { "memory_mib": memory },
        // what the owner may change; its disk only grows
        "size": c.filter(|_| p == Place::Owner).map(|c| json!({
            "cores": c["cpuMillis"].as_u64().unwrap_or(0) as f64 / 1000.0,
            "memory_mib": memory,
            "disk_gib": (c["rootBytes"].as_u64().unwrap_or(0) + c["homeBytes"].as_u64().unwrap_or(0)) >> 30,
        })),
        "fits": fits,
        "chips": chips,
        "box": c.map(|c| c["box"].clone()),
        "heard": h.at,
        "can": {
            "startStop": may(p, Action::StartStop), "settings": may(p, Action::Settings), "console": may(p, Action::Console),
            "kick": may(p, Action::KickBan) && g.is_some_and(|g| g.commands.kick.is_some()),
            "ban": may(p, Action::KickBan) && g.is_some_and(|g| g.commands.ban.is_some()),
            "say": may(p, Action::KickBan) && g.is_some_and(|g| g.commands.say.is_some()),
            "invite": may(p, Action::Invite), "mods": may(p, Action::Mods), "worlds": may(p, Action::Worlds),
            "chipIn": may(p, Action::ChipIn) && p != Place::Owner, "delete": may(p, Action::Delete),
            "join": may(p, Action::Join),
        },
    })
}

impl Games {
    /// The window's `games` command
    pub fn handle(&'static self, src: Arc<dyn Source>, a: &Value) -> Result<Value, String> {
        let id = a["id"].as_str().unwrap_or_default();
        match a["do"].as_str().unwrap_or_default() {
            "servers" => self.servers(&src),
            "server" => self.server(&src, id),
            "room" => Ok(self.room(&src, a["game"].as_str().unwrap_or_default())),
            "create" => self.create(&src, a),
            what @ ("start" | "stop" | "restart") => {
                let k = self.known(&*src, id)?;
                if k.entry.is_some() {
                    return match self.change(&*src, id, json!({ "id": id, "do": what })) {
                        // its box cannot run it now: the page offers to move it
                        Err(e) if what == "start" && box_cannot(&e) => Ok(self.move_offer(&*src, id, &plain(e))),
                        r => {
                            if what == "stop" && r.is_ok() {
                                self.take_after_stop(&src, id);
                            }
                            r.map_err(plain)
                        }
                    };
                }
                if !may(k.place, Action::StartStop) {
                    return Err("only the server's owner and managers may".into());
                }
                // a manager starts and stops the game; its VM is the owner's
                if what != "start" {
                    self.ask(&*src, &k, node_ask(&k.node, json!({ "do": "stop" })), CHANGE_WAIT)?;
                }
                if what != "stop" {
                    self.ask(&*src, &k, node_ask(&k.node, json!({ "do": "start" })), CHANGE_WAIT)?;
                }
                self.st().heard.remove(id);
                Ok(json!({}))
            }
            what @ ("delete" | "restore" | "purge") => {
                let k = self.known(&*src, id)?;
                k.entry.as_ref().ok_or("only the server's owner may")?;
                self.change(&*src, id, json!({ "id": id, "do": what }))
            }
            "resize" => {
                let k = self.known(&*src, id)?;
                k.entry.as_ref().ok_or("only the server's owner may")?;
                self.change(&*src, id, resize_ask(id, a)?).map_err(plain)
            }
            "configure" => self.configure(&*src, id, a),
            "console" => {
                let k = self.known(&*src, id)?;
                self.ask(&*src, &k, node_ask(&k.node, json!({ "do": "console", "after": a["after"].as_u64().unwrap_or(0) })), LOOK_WAIT)
            }
            "command" => {
                let k = self.known(&*src, id)?;
                let line = a["line"].as_str().unwrap_or_default();
                self.ask(&*src, &k, node_ask(&k.node, json!({ "do": "command", "line": line })), LOOK_WAIT)
            }
            what @ ("kick" | "ban") => {
                let k = self.known(&*src, id)?;
                let r = self.ask(&*src, &k, node_ask(&k.node, json!({ "do": what, "name": a["name"].as_str().unwrap_or_default() })), LOOK_WAIT)?;
                self.st().heard.entry(id.into()).or_default().at = 0;
                Ok(r)
            }
            "say" => {
                let k = self.known(&*src, id)?;
                self.ask(&*src, &k, node_ask(&k.node, json!({ "do": "say", "text": a["text"].as_str().unwrap_or_default() })), LOOK_WAIT)
            }
            "modSearch" => self.mod_search(&*src, id, a["q"].as_str().unwrap_or_default()),
            "modInstall" => self.mod_install(&*src, id, a["mod"]["project"].as_str().unwrap_or_default()),
            what @ ("modSwitch" | "modRemove") => {
                let k = self.known(&*src, id)?;
                let name = a["name"].as_str().unwrap_or_default();
                let req = if what == "modSwitch" { json!({ "do": "mod-switch", "name": name, "on": a["on"] == true }) } else { json!({ "do": "mod-remove", "name": name }) };
                self.ask(&*src, &k, node_ask(&k.node, req), LOOK_WAIT)?;
                self.st().heard.entry(id.into()).or_default().at = 0;
                Ok(json!({ "restart": true }))
            }
            "revoke" => self.revoke(&*src, id, a["who"].as_str().unwrap_or_default()),
            "chipIn" => self.chip_in(&*src, id, a),
            "takeBack" => self.chip_in(&*src, id, &json!({ "memoryMib": 0, "cores": 0 })),
            "join" => self.join(&src, id),
            "move" => self.move_server(&src, id),
            "backupNow" => self.backup_now(&src, id),
            "rollBack" => self.roll_back(&src, id, a),
            other => Err(format!("{other:?}: not a games action")),
        }
    }

    /// A member taken off the owner's invite list: the list signed again
    /// without them, which the network then refuses
    fn revoke(&self, src: &dyn Source, id: &str, who: &str) -> Result<Value, String> {
        let k = self.known(src, id)?;
        k.entry.as_ref().ok_or("only the server's owner may")?;
        let who = key32(who).ok_or("which member?")?;
        let list: commonty_network::kept::Invites = src
            .invites(&k.thing)
            .and_then(|r| serde_json::from_str(r["body"].as_str()?).ok())
            .ok_or("no invite list for this server yet")?;
        let keep = |v: &[String]| v.iter().filter_map(|h| key32(h)).filter(|x| *x != who).collect::<Vec<_>>();
        src.sign_invites(&k.name, &keep(&list.invited), &keep(&list.managers))?;
        self.st().heard.entry(id.into()).or_default().at = 0;
        Ok(json!({}))
    }

    fn change(&self, src: &dyn Source, id: &str, ask: Value) -> Result<Value, String> {
        let c = src.controller("game-change", &ask)?;
        let mut st = self.st();
        st.changed(src.now(), &c);
        st.heard.remove(id);
        drop(st);
        self.save(src);
        Ok(json!({ "id": id, "state": state(Some(&c), None, false) }))
    }

    /// Start, from the ribbon: the server made at the controller with the
    /// catalogue's cores, memory and disk, then its settings given to its
    /// box once it is placed there
    fn create(&'static self, src: &Arc<dyn Source>, a: &Value) -> Result<Value, String> {
        let (me, _) = src.me()?;
        self.load(&**src, &me);
        let g = catalogue().game(a["game"].as_str().unwrap_or_default()).ok_or("a game from the library")?;
        let settings = settings_ask(&g.id, a)?;
        let placement = a["placement"].as_str().unwrap_or("any");
        // said before anything is made; the controller checks again
        {
            let st = self.st();
            if let Some(why) = st.list.as_ref().and_then(|l| no_room(l, g, placement)) {
                return Err(why);
            }
        }
        let key = src.ssh_key()?;
        let mut taken: BTreeSet<String> = self.st().games().iter().filter_map(|c| c["name"].as_str().map(String::from)).collect();
        let mut id = [0u8; 8];
        getrandom::getrandom(&mut id).map_err(|e| e.to_string())?;
        let id = hex::encode(id);
        let mut tries = 0;
        let c = loop {
            let name = new_name(g, &taken);
            match src.controller("game-create", &create_ask(&id, &name, g, placement, &key)) {
                // a name a computer of theirs has, which this list does not show
                Err(e) if e.contains("by that name already") && tries < 4 => {
                    tries += 1;
                    taken.insert(name);
                }
                r => break r.map_err(plain)?,
            }
        };
        {
            let mut st = self.st();
            st.changed(src.now(), &c);
            st.configuring.insert(id.clone(), (src.now(), settings));
        }
        self.save(&**src);
        self.configure_later(src, &id);
        Ok(json!({ "id": id, "name": c["name"], "game": g.id, "owner": Value::Null, "state": state(Some(&c), None, false) }))
    }

    // the new server's settings, tried on its box until it has the server
    fn configure_later(&'static self, src: &Arc<dyn Source>, id: &str) {
        let (s, id) = (src.clone(), id.to_string());
        src.later(Box::new(move || loop {
            let Some((since, settings)) = self.st().configuring.get(&id).cloned() else { return };
            if s.now() > since.saturating_add(CONFIGURE_FOR) {
                self.st().configuring.remove(&id);
                return;
            }
            let given = self.known(&*s, &id).and_then(|k| self.ask(&*s, &k, box_ask(&k.node, json!({ "do": "configure", "settings": settings })), LOOK_WAIT));
            if let Ok(shown) = given {
                let mut st = self.st();
                st.configuring.remove(&id);
                st.heard.entry(id.clone()).or_default().settings = shown;
                return;
            }
            // the box takes the order within seconds; the list says where
            self.st().asked = None;
            self.list_later(&s);
            s.sleep(Duration::from_secs(3));
        }));
    }

    /// Settings saved on the server's box, and a running server started again
    /// to take them (its VM's start is when the box hands the runner its spec)
    fn configure(&self, src: &dyn Source, id: &str, a: &Value) -> Result<Value, String> {
        let k = self.known(src, id)?;
        if !may(k.place, Action::Settings) {
            return Err("only the server's owner and managers may".into());
        }
        let game = if k.game.is_empty() { self.st().heard.get(id).and_then(|h| h.status["game"].as_str().map(String::from)).unwrap_or_default() } else { k.game.clone() };
        let settings = settings_ask(&game, a)?;
        let shown = self.ask(src, &k, box_ask(&k.node, json!({ "do": "configure", "settings": settings })), LOOK_WAIT)?;
        self.st().configuring.remove(id);
        self.st().heard.entry(id.into()).or_default().settings = shown;
        let running = k.entry.as_ref().is_some_and(|c| c["running"] == true && c["trashed"].as_u64().unwrap_or(0) == 0);
        if running && a["restart"] != false {
            self.change(src, id, json!({ "id": id, "do": "restart" }))?;
            return Ok(json!({ "restarted": true }));
        }
        Ok(json!({ "restarted": false }))
    }

    fn chip_in(&self, src: &dyn Source, id: &str, a: &Value) -> Result<Value, String> {
        let k = self.known(src, id)?;
        if k.entry.is_some() {
            return Err("your own server draws on your allowance already".into());
        }
        let memory = a["memoryMib"].as_u64().unwrap_or(0) << 20;
        let cpu = (a["cores"].as_f64().unwrap_or(0.0) * 4.0).round().max(0.0) as u64 * 250;
        let giving = memory + cpu > 0;
        if giving && !may(k.place, Action::ChipIn) {
            return Err("guests join; members chip in".into());
        }
        let invites = if giving { Some(src.invites(&k.thing).ok_or("its owner's invite list has not reached this device yet")?) } else { None };
        let r = src.controller("game-chip-in", &json!({ "server": k.thing, "cpuMillis": cpu, "memory": memory, "invites": invites }))?;
        let mut st = self.st();
        st.asked = None;
        if let Some(l) = st.list.as_mut().and_then(|l| l.as_object_mut()) {
            let given = l.entry("chippedIn").or_insert(json!([]));
            if let Some(all) = given.as_array_mut() {
                all.retain(|x| x["server"] != k.thing.as_str());
                if giving {
                    all.push(json!({ "server": k.thing, "name": k.name, "owner": k.owner, "running": r["running"], "mine": r["mine"], "chipped": r["chipped"] }));
                }
            }
        }
        drop(st);
        self.save(src);
        Ok(json!({ "stopped": r["stopped"] == true }))
    }

    /// Join: a packet to the server's address over this device's network,
    /// which wakes it if it is asleep; the page shows it starting until it
    /// says it runs
    fn join(&'static self, src: &Arc<dyn Source>, id: &str) -> Result<Value, String> {
        let k = self.known(&**src, id)?;
        let game = if k.game.is_empty() { self.st().heard.get(id).and_then(|h| h.status["game"].as_str().map(String::from)).unwrap_or_default() } else { k.game.clone() };
        let form = self.st().heard.get(id).map(|h| h.settings["settings"].clone()).unwrap_or_default();
        let port = catalogue().game(&game).map(|g| port(g, &form)).filter(|p| *p != 0).unwrap_or(1);
        let address = format!("{}.internal", k.node);
        src.poke(&address, port)?;
        {
            let mut st = self.st();
            st.joining.insert(id.into(), src.now());
            if let Some(h) = st.heard.get_mut(id) {
                h.at = 0;
            }
        }
        self.look_later(src, id, true);
        Ok(json!({ "joining": true }))
    }

    fn mods_of(&self, k: &Known) -> Result<(&'static Game, &'static commonty_games_core::catalogue::Mods), String> {
        let game = if k.game.is_empty() { self.st().heard.get(&k.id).and_then(|h| h.status["game"].as_str().map(String::from)).unwrap_or_default() } else { k.game.clone() };
        let g = catalogue().game(&game).ok_or("a game the library does not know")?;
        Ok((g, g.mods.as_ref().ok_or("this game takes no mods")?))
    }

    fn mod_search(&self, src: &dyn Source, id: &str, q: &str) -> Result<Value, String> {
        use commonty_games_mods::{modrinth, thunderstore};
        let k = self.known(src, id)?;
        let (_, m) = self.mods_of(&k)?;
        let get = |url: &str| -> Result<Value, String> { serde_json::from_slice(&src.mods_get(url)?).map_err(|_| "the mod source said something else".to_string()) };
        let found = match m.source {
            ModSource::Modrinth => modrinth::search(&get(&modrinth::search_url(q, m.loader.as_deref(), None, false))?),
            ModSource::Thunderstore => thunderstore::search(&get(&thunderstore::search_url(m.community.as_deref().unwrap_or_default(), q))?),
            _ => return Err("this game's mods come as files: drop one here".into()),
        }
        .map_err(|e| e.to_string())?;
        Ok(json!(found.iter().take(20).map(|f| json!({ "project": f.project, "name": f.name, "summary": f.summary, "downloads": f.downloads })).collect::<Vec<_>>()))
    }

    // the Minecraft version a server runs, for Modrinth: its setting, or
    // Modrinth's newest release when it says latest
    fn game_version(&self, src: &dyn Source, g: &Game, form: &Value) -> Result<String, String> {
        let var = g.settings.iter().find(|s| {
            let v = s.var.to_ascii_uppercase();
            v.contains("VERSION") && (v.starts_with("MC_") || v.starts_with("MINECRAFT") || v.starts_with("VANILLA"))
        });
        let set = var.and_then(|s| form[&s.var].as_str().map(String::from).or(Some(s.default.clone()))).unwrap_or_default();
        if !set.is_empty() && set != "latest" {
            return Ok(set);
        }
        let tags: Value = serde_json::from_slice(&src.mods_get("https://api.modrinth.com/v2/tag/game_version")?).map_err(|_| "Modrinth said something else".to_string())?;
        tags.as_array().into_iter().flatten().find(|t| t["version_type"] == "release").and_then(|t| t["version"].as_str().map(String::from))
            .ok_or_else(|| "set the server's game version in Settings first".into())
    }

    /// A mod and what it requires, from its source, checked, and put in the
    /// server's mod folder; the server asks to be restarted
    fn mod_install(&self, src: &dyn Source, id: &str, project: &str) -> Result<Value, String> {
        use commonty_games_mods::{check, modrinth, thunderstore, with_dependencies, Error};
        let k = self.known(src, id)?;
        if !may(k.place, Action::Mods) {
            return Err("only the server's owner and managers may".into());
        }
        let (g, m) = self.mods_of(&k)?;
        let form = self.st().heard.get(id).map(|h| h.settings["settings"].clone()).unwrap_or_default();
        let get = |url: &str| -> Result<Value, Error> { serde_json::from_slice(&src.mods_get(url).map_err(Error::Network)?).map_err(|_| Error::Answer("not JSON")) };
        let files = match m.source {
            ModSource::Modrinth => {
                let loader = m.loader.clone().ok_or("this game's loader is not known")?;
                let gv = self.game_version(src, g, &form)?;
                with_dependencies(project, &mut |p| modrinth::pick(p, &get(&modrinth::versions_url(p, &loader, &gv))?, &loader, &gv))
            }
            ModSource::Thunderstore => with_dependencies(project, &mut |p| thunderstore::pick(&get(&thunderstore::package_url(p).ok_or(Error::Answer("a package name"))?)?)),
            _ => return Err("this game's mods come as files: drop one here".into()),
        }
        .map_err(|e| e.to_string())?;
        let mut installed = vec![];
        for f in &files {
            let bytes = src.mods_get(&f.url)?;
            check(f, &bytes).map_err(|e| e.to_string())?;
            if bytes.len() > MOD_MOST {
                return Err(format!("{} is larger than the 6 MB a mod may be here yet", f.file_name));
            }
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            self.ask(src, &k, node_ask(&k.node, json!({ "do": "mod-install", "name": f.file_name, "bytes_b64": b64 })), CHANGE_WAIT)?;
            installed.push(f.file_name.clone());
        }
        self.st().heard.entry(id.into()).or_default().at = 0;
        Ok(json!({ "restart": true, "installed": installed }))
    }
}

impl Games {
    /// The member's own servers, out of Trash, by id
    pub fn owned(&self) -> Vec<String> {
        self.st().games().iter().filter(|c| c["trashed"].as_u64().unwrap_or(0) == 0).filter_map(|c| c["id"].as_str().map(String::from)).collect()
    }

    /// Whether a pass taking backups into storage is due
    pub fn worlds_due(&self, now: u64) -> bool {
        let st = self.st();
        !st.taking && now >= st.passed.saturating_add(crate::games_worlds::PASS_EVERY)
    }

    pub fn list_asked(&self) -> Option<u64> {
        self.st().asked
    }

    pub fn list_heard(&self, now: u64, answer: Result<Value, String>) {
        self.st().listed(now, answer);
    }

    pub fn take_start(&self) -> bool {
        let mut st = self.st();
        !std::mem::replace(&mut st.taking, true)
    }

    pub fn took(&self, id: &str, why: Option<String>) {
        let mut st = self.st();
        match why {
            Some(e) => st.took.insert(id.to_string(), e),
            None => st.took.remove(id),
        };
        // the page reads the kept worlds again
        if let Some(h) = st.heard.get_mut(id) {
            h.at = 0;
        }
    }

    pub fn take_end(&self, now: u64) {
        let mut st = self.st();
        st.taking = false;
        st.passed = now;
    }

    pub fn roll_start(&self, id: &str) -> bool {
        let mut st = self.st();
        if st.rolling.get(id).is_some_and(Option::is_none) {
            return false;
        }
        st.rolling.insert(id.to_string(), None);
        true
    }

    pub fn roll_end(&self, id: &str, why: Option<String>) {
        let mut st = self.st();
        match why {
            Some(e) => st.rolling.insert(id.to_string(), Some(e)),
            None => st.rolling.remove(id),
        };
        if let Some(h) = st.heard.get_mut(id) {
            h.at = 0;
        }
    }

    /// The account's servers, for the backups pass: the list as last heard
    pub fn load_for(&self, src: &dyn Source) -> Result<(), String> {
        let (me, _) = src.me()?;
        self.load(src, &me);
        Ok(())
    }
}

/// The servers `account` (with this device, `device`) is invited to by
/// others, from the records the device holds: each game server the records
/// place on a box, whose place for this device is more than nobody
pub fn invited_from(f: &commonty_network::records::Facts, account: &[u8; 32], device: &[u8; 32]) -> Vec<Invited> {
    use commonty_network::records::{game_place, HostedKind};
    let device = commonty_transport::NodeKey(*device);
    let label_of = |k: &[u8; 32]| {
        use commonty_network::addr::label;
        f.people.iter().find(|p| &p.account == k && !p.guest).map(|p| label(&p.name))
            .or_else(|| f.orgs.iter().find(|o| &o.key == k).map(|o| label(&o.name)))
            .filter(|l| !l.is_empty())
    };
    f.hosted.iter().filter(|h| h.kind == HostedKind::GameServer && &h.owner != account).filter_map(|h| {
        let owner = label_of(&h.owner)?;
        let node = format!("{}.{owner}", h.name);
        let place = game_place(f, &h.carrier, &node, &device);
        (place != Place::Nobody).then(|| Invited { node, name: h.name.clone(), owner, owner_key: h.owner, carrier: h.carrier.0, thing: h.thing.clone(), place })
    }).collect()
}

/// Who may join a server by the records: its invite list's members and
/// managers, and the guests granted it
pub fn players_from(f: &commonty_network::records::Facts, thing: &str) -> Vec<(String, String, bool)> {
    let name = |k: &[u8; 32]| f.people.iter().find(|p| &p.account == k).map(|p| (p.name.clone(), p.guest));
    let mut out: Vec<(String, String, bool)> = vec![];
    let mut add = |k: &[u8; 32]| {
        if let Some((n, guest)) = name(k) {
            let id = hex::encode(k);
            if !out.iter().any(|o| o.0 == id) {
                out.push((id, n, guest));
            }
        }
    };
    if let Some(s) = f.servers.iter().find(|s| s.thing == thing) {
        s.managers.iter().chain(&s.invited).for_each(&mut add);
    }
    f.guests.grants.iter().filter(|g| g.thing == thing).for_each(|g| add(&g.guest));
    out
}

/// A request to the controller, signed by this device
pub fn controller_call(d: &commonty_app_device::device::Device, op: &str, payload: &Value) -> Result<Value, String> {
    let control = commonty_app_device::control::Control::from_fleet()?;
    let key = d.with_client(|c| Ok(c.device_key()))?;
    let device = hex::encode(key.public());
    let answer = control.call(&|m| key.sign(m), &device, op, payload.to_string())?;
    serde_json::from_str(&answer).map_err(|e| e.to_string())
}

/// The device's own source: its controller calls, its transport to the
/// boxes, its network records and network
pub struct Live(pub tauri::AppHandle);

impl Live {
    fn device(&self) -> tauri::State<'_, commonty_app_device::device::Device> {
        use tauri::Manager;
        self.0.state::<commonty_app_device::device::Device>()
    }
}

impl Source for Live {
    fn me(&self) -> Result<(String, [u8; 32]), String> {
        let d = self.device();
        let b = d.bound().filter(|b| !b.joining).ok_or("not signed in")?;
        let account = b.key().ok_or("account.json is damaged")?;
        Ok((b.username, account))
    }

    fn controller(&self, op: &str, payload: &Value) -> Result<Value, String> {
        controller_call(&self.device(), op, payload)
    }

    fn ask(&self, carrier: &[u8; 32], ask: &Value, wait: Duration) -> Result<Value, String> {
        let d = self.device();
        let (addr, t, rt) = d.with_client(|cl| d.net.box_dial_key(cl, carrier).ok_or_else(|| "not connected to the fleet".to_string()))?;
        let line = ask.to_string();
        let got = rt.block_on(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            tokio::time::timeout(wait, async {
                let conn = t.dial(&addr, commonty_storage_net::game::ALPN).await.map_err(|e| e.to_string())?;
                let mut s = conn.open().await.map_err(|e| e.to_string())?;
                s.send.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
                s.send.shutdown().await.map_err(|e| e.to_string())?;
                let mut out = Vec::new();
                (&mut s.recv).take(10 << 20).read_to_end(&mut out).await.map_err(|e| e.to_string())?;
                Ok::<_, String>(out)
            })
            .await
            .map_err(|_| "its box did not answer".to_string())?
        })?;
        let v: Value = serde_json::from_slice(&got).map_err(|_| "its box said something else".to_string())?;
        match v.get("ok") {
            Some(ok) => Ok(ok.clone()),
            None => Err(v["error"].as_str().unwrap_or("its box refused").to_string()),
        }
    }

    fn invited(&self) -> Vec<Invited> {
        let d = self.device();
        let (Ok((_, account)), Some(k)) = (self.me(), d.privnet.held()) else { return vec![] };
        let Ok(device) = d.with_client(|c| Ok(c.device_key().public())) else { return vec![] };
        invited_from(&k.facts(commonty_app_device::device::now()), &account, &device)
    }

    fn players_of(&self, thing: &str) -> Vec<(String, String, bool)> {
        self.device().privnet.held().map(|k| players_from(&k.facts(commonty_app_device::device::now()), thing)).unwrap_or_default()
    }

    fn names(&self) -> BTreeMap<String, String> {
        let Some(k) = self.device().privnet.held() else { return BTreeMap::new() };
        k.facts(commonty_app_device::device::now()).people.iter().map(|p| (hex::encode(p.account), p.name.clone())).collect()
    }

    fn invites(&self, thing: &str) -> Option<Value> {
        use commonty_network::kept::{Invites, Rec};
        let k = self.device().privnet.held()?;
        k.all().iter().filter_map(|r| match Rec::decode(r) {
            Some(Rec::Invites { body, by, sig }) => {
                let list: Invites = serde_json::from_str(&body).ok()?;
                (list.thing == thing).then_some((list.version, json!({ "body": body, "by": by, "sig": sig })))
            }
            _ => None,
        }).max_by_key(|(v, _)| *v).map(|(_, r)| r)
    }

    fn sign_invites(&self, name: &str, invited: &[[u8; 32]], managers: &[[u8; 32]]) -> Result<(), String> {
        let d = self.device();
        let account = d.account_key()?;
        let me = d.with_client(|c| Ok(c.device_key()))?;
        d.privnet.sign_invites(&account, name, invited, managers, me.as_ref())
    }

    fn poke(&self, address: &str, port: u16) -> Result<(), String> {
        let d = self.device();
        let (router, rt, _) = d.net.router().ok_or("not connected to the fleet")?;
        if let Some((stack, ip)) = d.privnet.reach(address) {
            rt.block_on(async move {
                if let Some((tx, mut rx)) = stack.open((ip, port).into()).await {
                    let _ = tokio::time::timeout(Duration::from_secs(2), rx.recv()).await;
                    drop(tx);
                }
            });
            return Ok(());
        }
        // joined through the system: the address straight
        let node = address.strip_suffix(".internal").unwrap_or(address);
        let ip = router.networks().iter().flat_map(|n| n.nodes.iter()).find(|x| x.key() == node).map(|x| std::net::IpAddr::from(x.v6))
            .ok_or("that server is not on a network this device is on")?;
        let _ = std::net::TcpStream::connect_timeout(&(ip, port).into(), Duration::from_secs(2));
        Ok(())
    }

    fn ssh_key(&self) -> Result<String, String> {
        let k = self.device().ssh_key()?;
        Ok(commonty_app_computers::computers::openssh_public(&k.verifying_key().to_bytes()))
    }

    fn mods_get(&self, url: &str) -> Result<Vec<u8>, String> {
        commonty_games_mods::fetch(url).map_err(|e| e.to_string())
    }

    fn dir(&self) -> Option<PathBuf> {
        Some(self.device().dir.clone())
    }

    fn store_read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        self.device().with_client(|c| match c.get(path) {
            Ok(b) => Ok(Some(b)),
            Err(commonty_storage::Error::NotFound(_)) => Ok(None),
            Err(e) => Err(e.to_string()),
        })
    }

    fn store_write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.device().with_client_lent(|c| {
            c.put(path, bytes).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })
    }

    fn store_put(&self, path: &str, file: &std::path::Path) -> Result<String, String> {
        let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
        self.device().with_client_lent(|c| {
            let v = c.put_reader(path, std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())?;
            Ok(commonty_storage::client::show_version(&v))
        })
    }

    fn store_versions(&self, path: &str) -> Result<Vec<String>, String> {
        self.device().with_client(|c| match c.history(path) {
            Ok(h) => Ok(h.iter().filter(|e| !e.deleted).map(|e| commonty_storage::client::show_version(&e.version)).collect()),
            Err(commonty_storage::Error::NotFound(_)) => Ok(vec![]),
            Err(e) => Err(e.to_string()),
        })
    }

    fn store_history(&self, path: &str) -> Result<Vec<(String, u64, u64)>, String> {
        self.device().with_client(|c| match c.history(path) {
            Ok(h) => Ok(h.iter().filter(|e| !e.deleted).map(|e| (commonty_storage::client::show_version(&e.version), e.time, e.size)).collect()),
            Err(commonty_storage::Error::NotFound(_)) => Ok(vec![]),
            Err(e) => Err(e.to_string()),
        })
    }

    fn store_piece(&self, path: &str, version: &str, offset: u64, len: usize) -> Result<(Vec<u8>, u64), String> {
        use std::io::{Read, Seek};
        let v = commonty_storage::client::parse_version(version).ok_or("not a version")?;
        self.device().with_client(|c| {
            let mut r = c.reader_of(path, v).map_err(|e| e.to_string())?;
            let total = r.size();
            r.seek(std::io::SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
            let mut out = Vec::with_capacity(len.min(8 << 20));
            r.take(len as u64).read_to_end(&mut out).map_err(|e| e.to_string())?;
            Ok((out, total))
        })
    }

    fn store_list(&self, prefix: &str) -> Vec<String> {
        self.device().with_client(|c| Ok(c.list().into_iter().map(|l| l.name).filter(|n| n.starts_with(prefix)).collect())).unwrap_or_default()
    }

    fn scratch(&self) -> Result<PathBuf, String> {
        let d = self.device().dir.join("games-backups");
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        Ok(d)
    }

    fn now(&self) -> u64 {
        commonty_app_device::device::now()
    }

    fn later(&self, f: Box<dyn FnOnce() + Send>) {
        std::thread::spawn(f);
    }

    fn sleep(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// The app's own screen state
pub fn live() -> &'static Games {
    static G: OnceLock<Games> = OnceLock::new();
    G.get_or_init(Games::default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_network::records::{Facts, Hosted, HostedKind, Person, Server};
    use commonty_transport::NodeKey;

    fn g(id: &str) -> &'static Game {
        catalogue().game(id).unwrap()
    }

    // what the app sends is what the box and its transport take: every ask
    // passed on (game::needs), the settings as the box reads them
    #[test]
    fn a_resize_is_asked_in_the_controllers_units() {
        let a = json!({ "cores": 2, "memoryMib": 6144, "diskGib": 40 });
        assert_eq!(resize_ask("x", &a).unwrap(), json!({ "id": "x", "do": "resize", "cpuMillis": 2000, "memory": 6144u64 << 20, "disk": 40u64 << 30 }));
        for bad in [json!({}), json!({ "cores": 0, "memoryMib": 6144, "diskGib": 40 }), json!({ "cores": 2, "memoryMib": u64::MAX, "diskGib": 40 }), json!({ "cores": 2, "memoryMib": 6144, "diskGib": u64::MAX })] {
            assert!(resize_ask("x", &bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn asks_are_what_the_box_takes() {
        use commonty_games_core::access::Action as A;
        use commonty_storage_net::game::needs;
        let n = "craft.dana";
        for (ask, want) in [
            (node_ask(n, json!({ "do": "status" })), A::Join),
            (node_ask(n, json!({ "do": "players" })), A::Join),
            (node_ask(n, json!({ "do": "mods" })), A::Join),
            (node_ask(n, json!({ "do": "console", "after": 0 })), A::Console),
            (node_ask(n, json!({ "do": "command", "line": "list" })), A::Console),
            (node_ask(n, json!({ "do": "kick", "name": "x" })), A::KickBan),
            (node_ask(n, json!({ "do": "say", "text": "hi" })), A::KickBan),
            (node_ask(n, json!({ "do": "stop" })), A::StartStop),
            (node_ask(n, json!({ "do": "mod-install", "name": "a.jar", "bytes_b64": "" })), A::Mods),
            (node_ask(n, json!({ "do": "save" })), A::Worlds),
            (node_ask(n, json!({ "do": "rollback", "save": 3 })), A::Worlds),
            (box_ask(n, json!({ "do": "settings" })), A::Settings),
            (box_ask(n, json!({ "do": "backups" })), A::Worlds),
            (box_ask(n, json!({ "do": "backup-get", "save": 3, "offset": 0 })), A::Worlds),
            (box_ask(n, json!({ "do": "backup-put", "offset": 0, "bytes_b64": "", "end": true })), A::Worlds),
        ] {
            assert_eq!(needs(&ask), Some(want), "{ask}");
        }
        let s = settings_ask("minecraft", &json!({ "settings": { "MOTD": "hi", "MAX_PLAYERS": 8, "ON": true, "x": null }, "autoStop": false, "autoStopMins": 30, "backupMins": 10 })).unwrap();
        let parsed: commonty_games_core::spec::Settings = serde_json::from_value(s.clone()).unwrap();
        assert_eq!(parsed.settings["MAX_PLAYERS"], "8");
        assert_eq!(parsed.settings["ON"], "1");
        assert!(!parsed.settings.contains_key("x"));
        assert_eq!((parsed.auto_stop, parsed.auto_stop_after_secs, parsed.backup_every_secs), (Some(false), Some(1800), Some(600)));
        assert_eq!(box_ask(n, json!({ "do": "configure", "settings": s }))["box"]["settings"]["game"], json!({ "catalogue": "minecraft" }));
        // left out: the game's defaults
        let d: commonty_games_core::spec::Settings = serde_json::from_value(settings_ask("valheim", &json!({})).unwrap()).unwrap();
        assert_eq!((d.auto_stop, d.auto_stop_after_secs, d.backup_every_secs), (None, None, None));
    }

    // the controller's ask: the catalogue's cores and memory, a disk with
    // room for the game twice and the system's quarter, a name not taken
    #[test]
    fn a_new_server_is_sized_from_the_catalogue() {
        let v = g("valheim");
        let a = create_ask("0123456789abcdef", "valheim", v, "mine", "ssh-ed25519 AAAA");
        assert_eq!(a["cpuMillis"], u64::from(v.cores) * 1000);
        assert_eq!(a["memory"], u64::from(v.memory_mib) << 20);
        assert_eq!(a["where"], "myHardwareOnly");
        let disk = a["disk"].as_u64().unwrap() / GIB;
        let root = (disk / 4).clamp(8, 32);
        assert!(disk - root >= v.disk_bytes.unwrap().div_ceil(GIB) * 2, "{disk}");
        // a game with no depot size is taken as 4 GiB: twice that and 4 GiB of room, past the root
        assert_eq!(disk_gib(g("terraria")), 20);
        let taken: BTreeSet<String> = ["valheim".to_string(), "valheim-2".to_string()].into();
        assert_eq!(new_name(v, &taken), "valheim-3");
        assert_eq!(new_name(g("minecraft"), &BTreeSet::new()), "minecraft");
        assert_eq!(port(v, &json!({})), 2456);
        assert_eq!(port(g("minecraft"), &json!({ "SERVER_PORT": "25570" })), 25570);
    }

    #[test]
    fn states_in_a_word() {
        let c = |v: Value| v;
        let w = |c: Option<&Value>, s: Value, joining: bool| {
            let h = Heard { status: s, ..Heard::default() };
            state(c, Some(&h), joining)["state"].as_str().unwrap().to_string()
        };
        let up = c(json!({ "running": true, "trashed": 0 }));
        assert_eq!(w(Some(&up), json!({ "vm": true, "status": { "status": "running" }, "want_running": true }), false), "running");
        assert_eq!(w(Some(&up), json!({ "vm": true, "status": { "status": "installing" }, "want_running": true }), false), "installing");
        assert_eq!(w(Some(&up), json!({ "vm": false, "asleep": true, "want_running": true }), false), "asleep");
        assert_eq!(w(Some(&up), json!({ "vm": false, "asleep": true, "want_running": true }), true), "starting", "a Join wakes it");
        assert_eq!(w(Some(&up), json!({ "vm": true, "status": { "status": "failed", "why": "exit 1" } }), false), "failed");
        assert_eq!(state(Some(&up), None, false)["state"], "running");
        assert_eq!(state(Some(&json!({ "running": true, "pending": "create" })), None, false)["state"], "starting");
        assert_eq!(state(Some(&json!({ "running": false, "trashed": 5 })), None, false)["state"], "trash");
        assert_eq!(state(Some(&json!({ "running": false, "failed": "no room" })), None, false)["why"], "no room");
        assert_eq!(state(Some(&json!({ "running": false })), None, false)["state"], "stopped");
        assert_eq!(state(None, None, false)["state"], "unknown");
    }

    // the controller asked as the Computers list is: once a minute at most,
    // closely while a change is under way, less often after failures
    #[test]
    fn the_list_is_paced() {
        use commonty_app_computers::computers::{LIST_BUSY_EVERY, LIST_EVERY};
        let t = 1_797_000_000;
        let mut st = State::default();
        assert!(st.list_due(t));
        st.listed(t, Ok(json!({ "games": [{ "id": "a", "running": true }] })));
        assert!(!st.list_due(t + LIST_EVERY - 1) && st.list_due(t + LIST_EVERY));
        st.changed(t + 1, &json!({ "id": "a", "running": true, "pending": "stop" }));
        assert_eq!(st.games()[0]["pending"], "stop", "a change is the list's newest word");
        assert!(st.list_due(t + LIST_BUSY_EVERY));
        st.listed(t + 10, Err("down".into()));
        st.listed(t + 200, Err("down".into()));
        assert!(st.wait > LIST_EVERY);
        assert_eq!(st.games().len(), 1, "a failure keeps the last list");
    }

    // the device's copy keeps no server's passwords
    #[test]
    fn the_kept_copy_has_no_passwords() {
        let mut st = State { who: "dana".into(), ..State::default() };
        st.heard.insert("a".into(), Heard { settings: json!({ "settings": { "MOTD": "hi" }, "secrets": [{ "label": "RCON", "value": "s3cret" }] }), ..Heard::default() });
        let k = serde_json::to_string(&st.kept()).unwrap();
        assert!(!k.contains("s3cret") && k.contains("MOTD"), "{k}");
        assert!(st.heard["a"].settings["secrets"].is_array(), "the page still has them in memory");
    }

    // servers others invited this account to, from the records: its own are
    // the controller's, one it has no place at is not there at all
    #[test]
    fn invited_servers_come_from_the_records() {
        let (dana, sam, eve) = ([1u8; 32], [2u8; 32], [3u8; 32]);
        let person = |account: [u8; 32], name: &str, device: u8| Person { account, name: name.into(), guest: false, devices: vec![("laptop".into(), NodeKey([device; 32]))] };
        let hosted = |owner: [u8; 32], name: &str| Hosted { owner, name: name.into(), kind: HostedKind::GameServer, carrier: NodeKey([50; 32]), thing: commonty_accounts_guests::game_thing(&owner, name) };
        let craft = commonty_accounts_guests::game_thing(&sam, "craft");
        let f = Facts {
            people: vec![person(dana, "Dana", 11), person(sam, "Sam", 12), person(eve, "Eve", 13)],
            hosted: vec![hosted(sam, "craft"), hosted(eve, "secret"), hosted(dana, "mine")],
            servers: vec![Server { thing: craft.clone(), managers: vec![], invited: vec![dana] }],
            ..Facts::default()
        };
        let got = invited_from(&f, &dana, &[11; 32]);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!((got[0].node.as_str(), got[0].owner.as_str(), got[0].place, got[0].carrier), ("craft.sam", "sam", Place::Player, [50; 32]));
        assert!(invited_from(&f, &dana, &[99; 32]).is_empty(), "another account's device");
        assert_eq!(players_from(&f, &craft), vec![(hex::encode(dana), "Dana".to_string(), false)]);
    }

    #[test]
    fn a_game_no_box_has_room_for_is_said_in_plain_words() {
        let list = json!({ "fits": { "any": [{ "cpuMillis": 2000, "memory": 4u64 << 30 }], "mine": [] }, "elsewhere": { "running": 0, "most": 1 } });
        let small = catalogue().game("terraria").unwrap();
        let big = catalogue().game("satisfactory").unwrap();
        assert_eq!(no_room(&list, small, "any"), None);
        assert_eq!(no_room(&list, big, "any").unwrap(), "No box has room for it now: Satisfactory needs 12 GB of memory and 4 cores.");
        assert!(no_room(&list, small, "mine").unwrap().starts_with("None of your boxes has room"));
        let full = json!({ "fits": { "any": [] }, "elsewhere": { "running": 1, "most": 1 } });
        assert!(no_room(&full, small, "any").unwrap().contains("already have a server running"));
        // a controller that says nothing of room is asked, and answers itself
        assert_eq!(no_room(&json!({}), big, "any"), None);
        assert_eq!(plain("refused no-box: no box hosts game servers yet".into()), "no box hosts game servers yet");
        assert_eq!(plain("could not reach the controller".into()), "could not reach the controller");
    }

    // listed only once the controller says Games is offered, to this account
    #[test]
    fn games_is_offered_only_when_the_controller_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let games = Games::default();
        assert!(!games.offered(dir.path(), "dana"), "never heard");
        let keep = |list: Value| {
            let kept = Kept { who: "dana".into(), list: Some(list), ..Kept::default() };
            std::fs::write(dir.path().join(KEPT), serde_json::to_vec(&kept).unwrap()).unwrap();
        };
        keep(json!({ "games": [] }));
        assert!(!games.offered(dir.path(), "dana"), "a controller that does not say");
        keep(json!({ "games": [], "offered": true }));
        assert!(games.offered(dir.path(), "dana"));
        assert!(!games.offered(dir.path(), "sam"), "another account's");
    }

    // the settings a moved server is given: what its old box showed, no passwords
    #[test]
    fn a_moved_server_is_configured_as_it_was() {
        let shown = json!({ "game": { "catalogue": "terraria" }, "settings": { "WORLD_NAME": "Midgard" }, "secrets": [{ "label": "p", "value": "s" }],
            "update_on_start": true, "auto_stop": { "enabled": false, "after_secs": 1200 }, "backup_every_secs": 600 });
        let asked = crate::games_worlds::asked_again("terraria", &shown);
        let s: commonty_games_core::spec::Settings = serde_json::from_value(asked.clone()).unwrap();
        assert_eq!((s.settings.len(), s.update_on_start, s.auto_stop, s.auto_stop_after_secs, s.backup_every_secs), (1, true, Some(false), Some(1200), Some(600)));
        assert!(!asked.to_string().contains("secrets"));
        serde_json::from_value::<commonty_games_core::spec::Settings>(crate::games_worlds::asked_again("terraria", &Value::Null)).unwrap();
    }
}
