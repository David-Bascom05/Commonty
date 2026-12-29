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
use crate::games_mods::Over;
use commonty_app_device::away;
use commonty_app_device::device::Device;
use commonty_app_device::invites::Stand;
use commonty_app_device::sitting::{Held, Sitting};
use base64::Engine;
use commonty_accounts_guests::access::{may, Action, Place};
use commonty_games_core::catalogue::{bundled, Catalogue, FoundAt, Game, ModSource, Mods, Site};
use commonty_games_core::state::{word, Status, Word};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// How a game asked to stop came to its end, by its box's word
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ended {
    Saved,
    // it did not end by itself, so its server ended it
    Cut,
    Unsaid,
}

const GIB: u64 = 1 << 30;
/// the copy of the last answers kept on the device, per account
pub const KEPT: &str = "games-kept";
// its earlier name, taken over at an unlock (seal_before)
const KEPT_BEFORE: &str = "games.json";
/// a server's page asks its box again after this long
const LIVE_EVERY: u64 = 3;
/// My servers asks each server's box at most this often
const STATUS_EVERY: u64 = 30;
/// a box's answer to a look at a server
pub(crate) const LOOK_WAIT: Duration = Duration::from_secs(8);
/// a box's answer to a change: a stop is the game's minute, then its world
const CHANGE_WAIT: Duration = Duration::from_secs(200);
/// how long a box may say nothing before the person is asked whether a server
/// ends without its game's word
const HEAR_WAIT: Duration = Duration::from_secs(20);
/// how long a game is waited for to stop its own way, its world saved: what
/// the box gives it. Past that the box ends the game itself and calls that
/// stopped too, so a later answer says nothing of the world
const SAVE_WAIT: Duration = Duration::from_secs(60);
/// the box's answers for a server with no game running (commonty-games-box,
/// its runner)
const NONE_RUNS: [&str; 4] = ["the server is asleep", "the server is not running", "the server has no spec yet", "the server has not come up yet"];
/// a server's system answers well within this after a start; one that has not
/// is said not to have come up, until it does
const COMES_UP_IN: u64 = 180;
/// a box from before it told this (`silent`) says a server's system does not
/// answer only after half a minute
const SAYS_SILENT: Duration = Duration::from_secs(40);
/// how such a box's answer begins (commonty-compute-box, qmp)
const NOT_ANSWERING: &str = "the VM is not answering";
/// how long the app keeps trying to give a new server its settings
const CONFIGURE_FOR: u64 = 900;
/// a mod's file, at most, in one ask (the ask is at most 8 MiB, in base64)
pub const MOD_MOST: usize = 6 << 20;
// a piece of one sent to a box that takes them so
const MOD_PIECE: usize = 4 << 20;
// what the box of an older release says of a game it knows no mods for
const NO_MODS_THERE: &str = "this game takes no mods";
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
    /// the servers others invited this account to, and it is on: a friend's,
    /// or one this person said yes to
    fn invited(&self) -> Vec<Invited>;
    /// those it was invited to by people who are no friends, still to be asked
    /// about (games.md)
    fn offers(&self) -> Vec<Invited> {
        vec![]
    }
    /// this person says yes to the invitation to `thing`
    fn agree(&self, _thing: &str) -> Result<(), String> {
        Err("That invitation is gone.".into())
    }
    /// accounts this person blocked (people.md): the servers those invite them
    /// to are not listed
    fn blocked(&self) -> Vec<[u8; 32]> {
        vec![]
    }
    /// who may join a server, by the records: account hex, name, guest or not
    fn players_of(&self, thing: &str) -> Vec<(String, String, bool)>;
    /// accounts' names, by hex
    fn names(&self) -> BTreeMap<String, String>;
    /// those of them who are members, not guests: who a server may invite
    fn members(&self) -> BTreeMap<String, String>;
    /// a server's invite list as its owner's device signed it, for a chip-in
    fn invites(&self, thing: &str) -> Option<Value>;
    /// the owner's invite list for server `name`, signed on this device
    fn change_invites(&self, name: &str, who: [u8; 32], stand: Stand) -> Result<(), String>;
    /// a packet to `address:port` over this device's network, which wakes an
    /// asleep server
    fn poke(&self, address: &str, port: u16) -> Result<(), String>;
    /// the SSH key a new server's first boot lets in, OpenSSH's one line
    fn ssh_key(&self) -> Result<String, String>;
    /// a GET from a mod source (commonty_games_mods::fetch)
    fn mods_get(&self, url: &str) -> Result<Vec<u8>, String>;
    /// what Steam says of a Workshop item (commonty_games_mods::named)
    fn steam_item(&self, _: &str) -> Result<Vec<u8>, String> { Err("Steam did not answer".into()) }
    /// a list of mods given to Thunderstore for a code (commonty_games_mods::thunderstore::share)
    fn mods_share(&self, _: &str) -> Result<Vec<u8>, String> { Err("Thunderstore did not answer".into()) }
    /// Whether servers may be rebuilt from here: not until the VM test of a
    /// rebuild (tests/games/games-rebuild-vm.nix) has passed
    fn rebuilds(&self) -> bool { false }
    /// what was just dropped on the window, taken once
    fn dropped(&self) -> Vec<std::path::PathBuf> { vec![] }
    /// what waits for the person's answer about this server, and once it came
    fn ask_first(&self, _id: &str, _paths: Vec<std::path::PathBuf>) {}
    fn asked(&self, _id: &str) -> Vec<std::path::PathBuf> { vec![] }
    /// the last answers as kept on this device, readable to it alone and only
    /// while unlocked; None: none, or kept in memory only
    fn kept(&self) -> Result<Option<Vec<u8>>, String>;
    fn keep(&self, bytes: &[u8]);
    /// the number of the sitting this source was made in while it stands:
    /// asked before each step, and wherever anything is kept (`Held`)
    fn here(&self) -> Option<u64>;
    /// the member's storage (games_worlds.rs): a file, or None
    fn store_read(&self, path: &str) -> Result<Option<Vec<u8>>, String>;
    fn store_write(&self, path: &str, bytes: &[u8]) -> Result<(), String>;
    /// a file on this device saved as `path`'s newest version: its id
    fn store_put(&self, path: &str, file: &std::path::Path) -> Result<String, String>;
    /// `path`'s versions, newest first, those deleted left out
    fn store_versions(&self, path: &str) -> Result<Vec<String>, String>;
    /// those versions with their times and sizes: (id, time, bytes)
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
    /// its planned stops, for those who may set them
    #[serde(default)]
    pub plan: Value,
    #[serde(default)]
    pub error: Option<String>,
    /// its system has answered since this app last started or stopped it
    #[serde(default)]
    pub came_up: bool,
    /// a box that can't say for how long its system has not answered said
    /// so first then
    #[serde(default)]
    pub silent_since: Option<u64>,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    who: String,
    list: Option<Value>,
    #[serde(default)]
    heard: BTreeMap<String, Heard>,
    #[serde(default)]
    configuring: BTreeMap<String, Form>,
    #[serde(default)]
    putting: BTreeMap<String, (String, String)>,
}

impl Heard {
    /// Whether its system answered since its start; its mods are a
    /// running game's word (what an app from before `came_up` kept)
    fn was_up(&self) -> bool {
        self.came_up || !self.mods.is_null()
    }

    /// For how long its system has not answered since it was started, in
    /// seconds, where its box says so
    fn silent(&self) -> Option<u64> {
        if self.error.is_none() {
            return self.status["silent"].as_u64();
        }
        let says = self.error.as_ref().is_some_and(|e| e.starts_with(NOT_ANSWERING));
        self.silent_since.filter(|_| says && !self.was_up()).map(|t| self.at.saturating_sub(t))
    }

    /// This look with what an earlier one heard and this one did not ask or
    /// was not told: a status alone, a box that did not answer, or one that
    /// left the settings or backups unanswered
    fn after(mut self, old: Heard, page: bool) -> Heard {
        self.came_up |= old.was_up();
        if self.error.as_ref().is_some_and(|e| e.starts_with(NOT_ANSWERING)) {
            self.silent_since = old.silent_since.or(Some(self.at));
        } else if self.error.is_some() {
            self.silent_since = old.silent_since;
        }
        if page && self.error.is_none() {
            if self.settings.is_null() { self.settings = old.settings; }
            if self.backups.is_null() { self.backups = old.backups; }
            if self.plan.is_null() && self.status["planned"].is_object() { self.plan = old.plan; }
            return self;
        }
        // but for who was on
        let players = if self.error.is_some() { Value::Null } else { old.players };
        let worlds = if self.worlds.is_null() { old.worlds } else { self.worlds.clone() };
        Heard { players, mods: old.mods, settings: old.settings, backups: old.backups, plan: old.plan, worlds, ..self }
    }
}

/// A new server's settings, waiting for its box
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Form {
    since: u64,
    /// higher for each form a server is given: its box takes none lower
    /// than the one it has
    number: u64,
    settings: Value,
}

impl Form {
    fn over(&self, now: u64) -> bool {
        now > self.since.saturating_add(CONFIGURE_FOR)
    }
}

/// The number of a form made now, after the one its box was last heard to have
pub(crate) fn next_number(now: u64, heard: &Value) -> u64 {
    now.saturating_mul(1000).max(heard["number"].as_u64().unwrap_or(0).saturating_add(1))
}

// what a box says to a form older than the one it has (commonty-compute-box)
const NEWER: &str = "newer settings are there already";

#[derive(Default)]
struct State {
    who: String,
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
    // a new server's settings, until its box has them: kept with the list,
    // sealed (the form may carry a password), so a lock loses none
    configuring: BTreeMap<String, Form>,
    // a kept world waiting to be put on a new server: of which, which version
    putting: BTreeMap<String, (String, String)>,
    // the moves this app carries, and what stands in the way of each
    carrying: BTreeMap<String, Option<String>>,
    // backups taken into storage: a pass under way, when the last ended,
    // and why a server's last was not taken
    taking: bool,
    passed: u64,
    took: BTreeMap<String, String>,
    // what Modrinth said a file is, by its sha512: project and version, or none of its own
    files: BTreeMap<String, Option<(String, String)>>,
    // a roll back under way, or why the last failed
    rolling: BTreeMap<String, Option<String>>,
}

/// The screen's state for one source
#[derive(Default)]
pub struct Games {
    state: Held<State>,
    // one copy written at a time, each of the state as it then is
    saving: Mutex<()>,
    // the servers whose game is waited for to save, by id: one let go of
    // ("Don't wait", "Keep it running") is not ended by an answer that comes
    // after
    waits: Mutex<BTreeMap<String, Arc<()>>>,
}

pub(crate) fn catalogue() -> &'static Catalogue {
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

/// A new server's network name: its game's, with a random ending. Who may
/// join hangs on `game:<owner>:<name>` (invite lists, guests' grants), and no
/// device can know it holds every record ever made for a plain name, so none
/// is taken twice
pub fn new_name(g: &Game, ending: [u8; 3]) -> String {
    named(g, "", ending)
}

/// The same with the name its owner asked for, as an address has it
fn named(g: &Game, asked: &str, ending: [u8; 3]) -> String {
    let base = [asked, &g.id, "server"].into_iter().find_map(|n| {
        let mut base = label(n);
        base.truncate(33);
        let base = base.trim_matches('-');
        (!base.is_empty()).then(|| base.to_string())
    }).unwrap_or_default();
    format!("{base}-{}", hex::encode(ending))
}

/// The controller's refusal of a new server as a person reads it: without
/// the code before it, and with the game's name where it says "this server".
/// Controllers up to 0.48 answer with one box's reason and no numbers: those
/// are said from `list`, their word on what the member may use
fn refused(e: String, g: &Game, mine: bool, list: &Value) -> String {
    let words = e.split_once("no-box: ").or_else(|| e.split_once("not-made: ")).map_or(e.as_str(), |(_, w)| w);
    if words == NO_IMAGE_YET {
        let boxes = if mine { "Your boxes" } else { "The boxes" };
        return format!("{boxes} are still getting ready for games. {} can be started once one is.", g.name);
    }
    if let Some(rest) = words.strip_prefix("this server") {
        return format!("{}{rest}", g.name);
    }
    let one = words.ends_with(ONE_ELSEWHERE);
    if one || UP_TO_048.contains(&words) { most_offered(g, mine, list, one, words) } else { words.to_string() }
}

// what controllers up to 0.48 answer
const PAST_ALLOWANCE: &str = "past your allowance on other people's boxes, with what was chipped in";
const ONE_ELSEWHERE: &str = " at a time on other people's boxes: stop one, or run this on your own";
const PAST_PIN: &str = "your boxes keep their fleet share: no room for more on My hardware only";
// a box makes its games image itself, and anew after an update of the boxes
const NO_IMAGE_YET: &str = "no box that may run it has the games image ready";
const ITS_BOX_FULL: &str = "its box has no room for it now";
const UP_TO_048: [&str; 4] = [
    PAST_ALLOWANCE,
    "no box that may run it has room for it now",
    "none of your boxes hosts game servers",
    PAST_PIN,
];

fn one_elsewhere(words: &str) -> Option<String> {
    let most = words.strip_suffix(ONE_ELSEWHERE)?;
    Some(format!("You may run {most} at a time on other people's boxes, and that many run there now. Stop one first."))
}

/// What a server of `g` needs and the most one box offers the member now.
/// Nothing a box runs is known here, nor how large it is: a box may offer
/// less than it has with nothing on it (up to 0.47, a quarter). So nothing is
/// advised but what `list` shows would help
fn most_offered(g: &Game, mine: bool, list: &Value, one: bool, words: &str) -> String {
    let said = |cpu: u64, memory: u64| {
        let cores = cpu as f64 / 1000.0;
        format!("{} GB of memory and {cores} core{}", ((memory >> 20) * 10 / 1024) as f64 / 10.0, if cores == 1.0 { "" } else { "s" })
    };
    let (cpu, memory) = (u64::from(g.cores.max(1)) * 1000, u64::from(g.memory_mib.max(512)) << 20);
    let res = |r: &Value| Some((r["cpuMillis"].as_u64()?, r["memory"].as_u64()?));
    let fits = |r: &Value| res(r).is_some_and(|(c, m)| c >= cpu && m >= memory);
    let on = |r: &Value| r["box"].as_str().filter(|b| !b.is_empty()).map(|b| format!(" ({b})")).unwrap_or_default();
    let (any, own, elsewhere) = (&list["room"]["any"], &list["room"]["mine"], &list["elsewhere"]);
    let full = elsewhere["running"].as_u64().zip(elsewhere["most"].as_u64()).is_some_and(|(n, most)| n >= most);
    let mut out = format!("{} needs {}.", g.name, said(cpu, memory));
    let mut add = |s: String| out.extend([" ", &s]);
    if mine {
        match res(own) {
            Some((c, m)) if !fits(own) => add(format!("The most one of your boxes offers My hardware only now is {}{}.", said(c, m), on(own))),
            _ => add("None of your boxes offers My hardware only that now.".into()),
        }
        if fits(any) && !full {
            add(format!("Any box has room for it{}.", on(any)));
        }
        return out;
    }
    match res(any) {
        Some((c, m)) if !fits(any) => add(format!("The most one box offers you now is {}{}.", said(c, m), on(any))),
        _ if !fits(any) => add("No box offers you that now.".into()),
        _ => {}
    }
    if one || (full && fits(any)) {
        let most = elsewhere["most"].as_u64().unwrap_or(1);
        add(format!("On other people's boxes you may run {most} game server{} at a time, and that many run there now.", if most == 1 { "" } else { "s" }));
        if fits(any) {
            add("Stop one to start this.".into());
        }
    } else if let Some((c, m)) = res(&elsewhere["free"]).filter(|_| words == PAST_ALLOWANCE) {
        add(format!("On other people's boxes you may use {} more now.", said(c, m)));
    } else if fits(any) {
        // the list was read after the refusal
        add("No box that may run it had that free just now.".into());
    }
    out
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
        if c["moving"].is_object() {
            return out("moving", "moving", "working", None);
        }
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
    if let Some(for_) = heard.and_then(Heard::silent) {
        return if joining || for_ < COMES_UP_IN { out("starting", "starting", "working", None) } else { out("silent", "did not come up", "broken", None) };
    }
    let Some(st) = heard.map(|h| &h.status).filter(|s| s.is_object()) else {
        return match c {
            Some(_) if joining => out("starting", "starting", "working", None),
            // the controller knows its VM is on, and nobody whether its system is
            Some(_) if heard.is_some_and(|h| h.error.is_some() && !h.was_up()) => out("unheard", "not heard from", "off", None),
            Some(_) => out("running", "running", "ok", None),
            None if joining => out("starting", "starting", "working", None),
            None => out("unknown", "not heard from", "off", heard.and_then(|h| h.error.clone())),
        };
    };
    let vm = st["vm"] == true;
    let asleep = st["asleep"] == true;
    let status: Option<Status> = serde_json::from_value(st["status"].clone()).ok();
    let want = st["want_running"] != false;
    if asleep && st["planned"]["off"].is_object() {
        return out("down", "down for now", "off", None);
    }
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

/// A refusal in its words, without the controller's code for it
pub(crate) fn said(e: String) -> String {
    let Some((_, words)) = e.split_once("not-changed: ") else { return e };
    match words {
        PAST_ALLOWANCE => "That is more than you may use on other people's boxes now. Make this server smaller, or stop something else of yours there.".into(),
        ITS_BOX_FULL => "Its box has no room for that now. Make this server smaller, or stop something else on that box.".into(),
        PAST_PIN => "That is more than My hardware only may use on its box now. Make this server smaller, or stop something else there.".into(),
        w => one_elsewhere(w).unwrap_or_else(|| w.replacen("this server", "This server", 1)),
    }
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

pub(crate) fn node_ask(node: &str, req: Value) -> Value {
    json!({ "node": node, "req": req })
}

fn box_ask(node: &str, verb: Value) -> Value {
    json!({ "node": node, "box": verb })
}

impl State {
    fn games(&self) -> Vec<Value> {
        self.list.as_ref().and_then(|l| l["games"].as_array().cloned()).unwrap_or_default()
    }

    fn game_heard(&self, id: &str) -> String {
        self.heard.get(id).and_then(|h| h.status["game"].as_str().map(String::from)).unwrap_or_default()
    }

    fn form_heard(&self, id: &str) -> Value {
        self.heard.get(id).map(|h| h.settings["settings"].clone()).unwrap_or_default()
    }

    // asked again by the next look
    fn look_again(&mut self, id: &str) {
        self.heard.entry(id.into()).or_default().at = 0;
    }

    fn mine(&self, id: &str) -> Option<Value> {
        self.games().into_iter().find(|g| g["id"] == id)
    }

    fn under_way(&self) -> bool {
        self.games().iter().any(|g| g["pending"].is_string() || g["purging"] == true || g["moving"].is_object())
    }

    /// whether the controller is due to be asked again, paced as the
    /// Computers list is (computers.rs, Paced)
    fn list_due(&self, now: u64) -> bool {
        use commonty_app_device::ask_pace::{BUSY_FOR, LIST_BUSY_EVERY, LIST_EVERY};
        let Some(at) = self.asked else { return true };
        let busy = self.under_way() && now < self.changed.saturating_add(BUSY_FOR);
        let every = if busy { LIST_BUSY_EVERY } else { self.wait.max(LIST_EVERY) };
        now >= at.saturating_add(every)
    }

    fn listed(&mut self, now: u64, answer: Result<Value, String>) {
        use commonty_app_device::ask_pace::{LIST_EVERY, LIST_MOST_WAIT};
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
        Kept { who: self.who.clone(), list: self.list.clone(), heard, configuring: self.configuring.clone(), putting: self.putting.clone() }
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

pub(crate) fn key32(hex_key: &str) -> Option<[u8; 32]> {
    hex::decode(hex_key).ok().and_then(|k| k.try_into().ok())
}

impl Games {
    // the state, while the sitting `src` was made in stands
    fn at<R>(&self, src: &dyn Source, f: impl FnOnce(&mut State) -> R) -> Result<R, String> {
        self.state.with(|| src.here(), f).ok_or_else(|| "locked".to_string())
    }

    /// Locked: nothing of the servers, who plays on them or their settings
    /// stays in memory; the next look reads what is kept
    pub fn forget(&self, ended: u64) {
        self.state.forget(ended);
    }

    // the account's last answers, read once a sitting, from the device's copy
    fn load(&'static self, src: &Arc<dyn Source>, who: &str) {
        let waiting = self.at(&**src, |st| {
            if st.loaded && st.who == who {
                return None;
            }
            let kept = src.kept();
            // not read, or a lock came meanwhile: taken for loaded with
            // nothing in it, the next save would write over what is kept
            src.here()?;
            let kept: Option<Kept> = match kept {
                Ok(b) => b.and_then(|b| serde_json::from_slice(&b).ok()),
                Err(e) => {
                    eprintln!("games: the kept list cannot be read: {e}");
                    return None;
                }
            };
            *st = State { who: who.to_string(), loaded: true, ..State::default() };
            if let Some(k) = kept.filter(|k| k.who == who) {
                st.list = k.list;
                st.heard = k.heard;
                st.configuring = k.configuring;
                st.putting = k.putting;
            }
            let all = st.configuring.len();
            st.configuring.retain(|_, f| !f.over(src.now()));
            Some((all > st.configuring.len(), st.configuring.keys().cloned().collect::<Vec<_>>(), st.putting.keys().cloned().collect::<Vec<_>>()))
        });
        let Ok(Some((gone, waiting, putting))) = waiting else { return };
        if gone {
            self.save(&**src);
        }
        // settings a lock or a quit kept from their box: given on
        for id in waiting {
            self.configure_later(src, &id);
        }
        for id in putting {
            self.put_later(src, &id);
        }
    }

    fn save(&self, src: &dyn Source) {
        let _one = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        // nothing read yet: nothing to keep, and what is kept stays
        let Ok(Some(kept)) = self.at(src, |st| st.loaded.then(|| st.kept())) else { return };
        if let Ok(b) = serde_json::to_vec(&kept) {
            src.keep(&b);
        }
    }

    /// the controller asked again behind the screen, when due
    pub(crate) fn list_later(&'static self, src: &Arc<dyn Source>) {
        let now = src.now();
        let due = self.at(&**src, |st| {
            let due = !st.listing && st.list_due(now);
            st.listing |= due;
            due
        });
        if due != Ok(true) {
            return;
        }
        let s = src.clone();
        src.later(Box::new(move || {
            let answer = s.controller("games", &Value::Null);
            let _ = self.at(&*s, |st| {
                st.listed(s.now(), answer);
                st.listing = false;
            });
            self.save(&*s);
        }));
    }

    pub fn known(&self, src: &dyn Source, id: &str) -> Result<Known, String> {
        let (me, account) = src.me()?;
        if is_node(id) {
            let inv = self.theirs(src)?.into_iter().find(|i| i.node == id).ok_or("no server by that name you are invited to")?;
            let game = self.at(src, |st| st.game_heard(id))?;
            return Ok(Known { id: id.into(), name: inv.name, game, owner: Some(inv.owner), node: inv.node, carrier: Some(inv.carrier), place: inv.place, thing: inv.thing, entry: None });
        }
        let c = self.at(src, |st| st.mine(id))?.ok_or("no server of yours by that id")?;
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

    // the servers of others this account is on. One it lends memory to is, so
    // that it can be taken back
    fn theirs(&self, src: &dyn Source) -> Result<Vec<Invited>, String> {
        let lent = self.lent(src)?;
        Ok(src.invited().into_iter().chain(src.offers().into_iter().filter(|i| lent.contains(&i.thing))).collect())
    }

    fn lent(&self, src: &dyn Source) -> Result<Vec<String>, String> {
        let l = self.at(src, |st| st.list.as_ref().map(|l| l["chippedIn"].clone()).unwrap_or_default())?;
        Ok(l.as_array().into_iter().flatten().filter_map(|x| x["server"].as_str().map(String::from)).collect())
    }

    /// The invitation shown as `id` is said yes to
    fn agree(&'static self, src: &Arc<dyn Source>, id: &str) -> Result<Value, String> {
        let blocked = src.blocked();
        let offer = src.offers().into_iter().find(|i| i.node == id && !blocked.contains(&i.owner_key));
        match offer {
            Some(i) => src.agree(&i.thing)?,
            // said yes to already, on another device or by a second press
            None if src.invited().iter().any(|i| i.node == id) => {}
            None => return Err("That invitation is gone.".into()),
        }
        self.servers(src)
    }

    /// The name of this account's own server `id`
    pub fn own_name(&self, src: &dyn Source, id: &str) -> Option<String> {
        self.known(src, id).ok().filter(|k| k.entry.is_some()).map(|k| k.name)
    }

    pub(crate) fn ask(&self, src: &dyn Source, k: &Known, ask: Value, wait: Duration) -> Result<Value, String> {
        let carrier = k.carrier.ok_or("the app has not found its box yet")?;
        src.ask(&carrier, &ask, wait)
    }

    /// what a server's box says of it now, asked behind the screen: its
    /// status, and on a page its players, mods and settings too
    fn look_later(&'static self, src: &Arc<dyn Source>, id: &str, page: bool) {
        let now = src.now();
        let look = self.at(&**src, |st| {
            let every = if page { LIVE_EVERY } else { STATUS_EVERY };
            let fresh = st.heard.get(id).is_some_and(|h| now < h.at.saturating_add(every) && (!page || !h.players.is_null() || h.error.is_some()));
            !fresh && st.looking.insert(id.to_string())
        });
        if look != Ok(true) {
            return;
        }
        let (s, id) = (src.clone(), id.to_string());
        src.later(Box::new(move || {
            let heard = self.look(&*s, &id, page);
            let _ = self.at(&*s, |st| {
                st.looking.remove(&id);
                if let Some(h) = heard {
                    let old = st.heard.remove(&id).unwrap_or_default();
                    let h = h.after(old, page);
                    st.heard.insert(id.clone(), h);
                }
                // a Join is over once the server says it runs
                let running = st.heard.get(&id).is_some_and(|h| h.status["status"]["status"] == "running");
                let joined = st.joining.get(&id).is_some_and(|t| running || s.now() > t.saturating_add(JOINING_FOR));
                if joined {
                    st.joining.remove(&id);
                }
            });
            self.save(&*s);
        }));
    }

    fn look(&self, src: &dyn Source, id: &str, page: bool) -> Option<Heard> {
        let k = self.known(src, id).ok()?;
        let at = src.now();
        let ask = |wait| self.ask(src, &k, node_ask(&k.node, json!({ "do": "status" })), wait);
        let mut said = ask(LOOK_WAIT);
        // never heard since its start: its box may be waiting for its system
        // still. That it has not answered shows meanwhile
        let new = said.is_err() && k.entry.as_ref().is_some_and(|c| c["running"] == true && c["pending"].is_null());
        if new && self.at(src, |st| {
            let h = st.heard.entry(id.into()).or_default();
            if h.error.is_none() && !h.was_up() { h.error = said.as_ref().err().cloned(); }
            !h.was_up()
        }) == Ok(true) {
            said = ask(SAYS_SILENT);
        }
        let status = match said {
            Ok(s) => s,
            // the worlds kept in storage need no box
            Err(e) => {
                let worlds = if page && k.entry.is_some() { self.worlds_of(src, id).unwrap_or(Value::Null) } else { Value::Null };
                return Some(Heard { at, error: Some(e), worlds, ..Heard::default() });
            }
        };
        let mut h = Heard { at, came_up: status["vm"] == true && status["silent"].is_null(), status, ..Heard::default() };
        if !page {
            return Some(h);
        }
        let game = if k.game.is_empty() { h.status["game"].as_str().unwrap_or_default().to_string() } else { k.game.clone() };
        let up = h.status["vm"] == true && h.status["status"]["status"] == "running";
        if up {
            h.players = self.ask(src, &k, node_ask(&k.node, json!({ "do": "players" })), LOOK_WAIT).unwrap_or(Value::Null);
            if catalogue().game(&game).is_some_and(|g| g.mods.is_some()) {
                h.mods = self.ask(src, &k, node_ask(&k.node, json!({ "do": "mods" })), LOOK_WAIT)
                    .unwrap_or_else(|e| if e.contains(NO_MODS_THERE) { json!({ "older": true }) } else { Value::Null });
            }
        }
        if h.players.is_null() {
            // nobody is on one that is off; of one that is up, who is on is not known
            h.players = json!({ "players": if h.status["vm"] == true { Value::Null } else { json!([]) } });
        }
        if may(k.place, Action::Settings) {
            h.settings = self.ask(src, &k, box_ask(&k.node, json!({ "do": "settings" })), LOOK_WAIT).unwrap_or(Value::Null);
            // a box of before the schedule says nothing of one
            if h.status["planned"].is_object() {
                h.plan = self.ask(src, &k, box_ask(&k.node, json!({ "do": "plan" })), LOOK_WAIT).unwrap_or(Value::Null);
            }
        }
        if may(k.place, Action::Worlds) && h.silent().is_none() {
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
        self.load(src, &me);
        self.list_later(src);
        self.moves_on(src);
        let (mine, heard, joining, failed, listed) =
            self.at(&**src, |st| (st.games(), st.heard.clone(), st.joining.clone(), st.failed.clone(), st.list.is_some()))?;
        // one this person lent memory to stays: it is taken back on its page
        let lent = self.lent(&**src)?;
        let blocked = src.blocked();
        let open = |i: &Invited| !blocked.contains(&i.owner_key);
        let (lent_to, offers): (Vec<Invited>, Vec<Invited>) = src.offers().into_iter().partition(|i| lent.contains(&i.thing));
        for i in lent_to.iter().filter(|i| open(i)) {
            // lending it memory was a yes
            if let Err(e) = src.agree(&i.thing) {
                eprintln!("games: a server lent memory to is not joined yet: {e}");
            }
        }
        let offers: Vec<Value> = offers.iter().filter(|i| open(i)).map(|i| json!({ "id": i.node, "name": i.name, "owner": i.owner })).collect();
        let invited: Vec<Invited> = src.invited().into_iter().filter(|i| open(i) || lent.contains(&i.thing)).collect();
        // (one that is joined by now is there already)
        let more = lent_to.into_iter().filter(|l| !invited.iter().any(|i| i.thing == l.thing)).collect::<Vec<_>>();
        let invited = [invited, more].concat();
        let short = |id: &str, name: &str, game: &str, owner: Option<&str>, c: Option<&Value>| {
            json!({ "id": id, "name": name, "game": game, "owner": owner, "state": state(c, heard.get(id), joining.contains_key(id)) })
        };
        // the deleted ones apart: Restore and Delete forever until they are gone
        let (trash, mine): (Vec<_>, Vec<_>) = mine.iter().partition(|c| c["trashed"].as_u64().unwrap_or(0) != 0);
        let own = |l: Vec<&Value>| -> Vec<Value> {
            l.into_iter().map(|c| short(c["id"].as_str().unwrap_or_default(), c["name"].as_str().unwrap_or_default(), c["game"].as_str().unwrap_or_default(), None, Some(c))).collect()
        };
        let (trash, mine) = (own(trash), own(mine));
        let invited: Vec<Value> = invited.iter()
            .map(|i| short(&i.node, &i.name, heard.get(&i.node).and_then(|h| h.status["game"].as_str()).unwrap_or_default(), Some(&i.owner), None))
            .collect();
        for s in mine.iter().chain(&invited) {
            if s["state"]["state"] != "stopped" && s["state"]["state"] != "trash" {
                self.look_later(src, s["id"].as_str().unwrap_or_default(), false);
            }
        }
        Ok(json!({ "mine": mine, "invited": invited, "offers": offers, "trash": trash, "listed": listed, "failed": failed }))
    }

    /// A server's page, as last heard; its box asked again behind it
    fn server(&'static self, src: &Arc<dyn Source>, id: &str) -> Result<Value, String> {
        let (me, _) = src.me()?;
        self.load(src, &me);
        let k = self.known(&**src, id)?;
        self.moves_on(src);
        self.look_later(src, id, true);
        let (heard, joining, list, rolling, took) = self.at(&**src, |st| {
            (st.heard.get(id).cloned().unwrap_or_default(), st.joining.contains_key(id), st.list.clone().unwrap_or(Value::Null), st.rolling.get(id).cloned(), st.took.get(id).cloned())
        })?;
        let mut p = page(&k, &heard, joining, &list, &src.names(), &src.players_of(&k.thing));
        // how many are on, where the game counts more than it names
        p["on"] = heard.players["on"].clone();
        p["rolling"] = json!(rolling.as_ref().is_some_and(Option::is_none));
        p["rollFailed"] = json!(rolling.flatten().or_else(|| heard.backups["moved_back"].as_str().map(str::to_string)));
        // not taken into storage, or not made on the box at all
        p["backupFailed"] = json!(took.or_else(|| heard.backups["failed"].as_str().map(str::to_string)));
        // a page for its owner on a move, and where its box is gone
        if let Some(c) = &k.entry {
            let word = |v: &Value| v.as_str().filter(|w| !w.is_empty()).map(String::from);
            p["moving"] = if c["moving"].is_object() {
                let said = self.carrying(&**src, |m| m.get(id).cloned().flatten()).flatten();
                json!({ "step": c["moving"]["step"], "box": c["moving"]["box"], "ours": c["moving"]["ours"], "said": said })
            } else {
                Value::Null
            };
            p["moveTo"] = c["move"].clone();
            p["moveFailed"] = json!(word(&c["moveFailed"]));
            p["left"] = c["left"].clone();
            // the newest of the backups in storage, for a new server
            p["fromBackup"] = if crate::games_moves::unreachable(c) { p["worlds"]["kept"][0]["at"].clone() } else { Value::Null };
        }
        // a world from another host: the owner's, where it can be laid out
        let takes = crate::games_worlds::Uploads::of(p["game"].as_str().unwrap_or_default());
        // a runner is as old as its server: one from before knows no mods for
        // this game, or not how its files lie, until the server is rebuilt
        let source = catalogue().game(p["game"].as_str().unwrap_or_default()).and_then(|g| g.mods.as_ref()).map(|m| m.source);
        let word = match source {
            Some(ModSource::Files) => Some("files"),
            Some(ModSource::Ids) => Some("ids"),
            _ => None,
        };
        p["modsOlder"] = json!(heard.mods["older"] == true || word.is_some_and(|w| heard.mods.is_object() && heard.mods[w] != true));
        // its box has a newer system for it
        p["renew"] = json!(src.rebuilds() && heard.status["renew"] == true);
        p["rebuildFailed"] = heard.status["rebuildFailed"].clone();
        p["can"]["modCode"] = json!(p["can"]["join"] == true && p["can"]["up"] == true && p["game"].as_str().and_then(commonty_games_mods::thunderstore::loader).is_some());
        p["can"]["modFiles"] = json!(cfg!(not(target_os = "android")) && p["can"]["mods"] == true && source != Some(ModSource::Ids));
        p["can"]["upload"] = json!(cfg!(not(target_os = "android")) && takes.is_some() && p["owner"].is_null());
        // which files those are, or how the game takes them itself
        p["worldFiles"] = json!(match takes {
            Some(kind) if p["can"]["upload"] == true => Some(kind.which()),
            None if p["owner"].is_null() => crate::games_worlds::takes_itself(p["game"].as_str().unwrap_or_default()),
            _ => None,
        });
        // whom the owner may be offered: people of the servers this account
        // plays on or runs, not themselves and not one who can join. Never a
        // list of the fleet's members; anyone else goes by their username
        // (docs/design/people.md)
        if k.entry.is_some() {
            let (_, account) = src.me()?;
            let out = |id: &str| id == hex::encode(account) || p["invited"].as_array().is_some_and(|all| all.iter().any(|x| x["id"] == id));
            let mine = self.at(&**src, |st| st.games())?;
            let theirs = self.theirs(&**src)?;
            let things = mine.iter().filter_map(|c| c["name"].as_str()).map(|n| commonty_accounts_guests::game_thing(&account, n));
            let mut met: BTreeMap<String, String> = theirs.iter().map(|i| (hex::encode(i.owner_key), i.owner.clone())).collect();
            for thing in things.chain(theirs.iter().map(|i| i.thing.clone())) {
                met.extend(src.players_of(&thing).into_iter().filter(|(_, _, guest)| !guest).map(|(id, name, _)| (id, name)));
            }
            p["known"] = met.iter().filter(|(id, _)| !out(id)).map(|(id, name)| json!({ "id": id, "name": name })).collect();
            let managers = src.invites(&k.thing).and_then(|r| serde_json::from_str::<commonty_network::kept::Invites>(r["body"].as_str()?).ok()).map(|l| l.managers).unwrap_or_default();
            for x in p["invited"].as_array_mut().into_iter().flatten() {
                x["manager"] = json!(managers.iter().any(|m| x["id"] == m.as_str()));
            }
        }
        Ok(p)
    }
}

/// A server's mods as the page lists them, each with its own page where one
/// is known
pub fn mods_shown(g: Option<&Game>, heard: &Value) -> Value {
    let of = g.and_then(|g| g.mods.as_ref());
    let mut mods = heard["mods"].as_array().cloned().unwrap_or_default();
    for m in &mut mods {
        let name = m["name"].as_str().unwrap_or_default();
        let page = match of {
            Some(o) if o.source == ModSource::Ficsit => Some(json!(commonty_games_mods::ficsit::page(name))),
            Some(Mods { ids: Some(i), .. }) => commonty_games_mods::named::page(i.site, name).map(Value::from),
            _ => None,
        };
        if let Some(page) = page {
            m["page"] = page;
        }
    }
    json!(mods)
}

/// A server's state as its box tells a guest: the same words as on a member's page
pub fn guests_state(status: Option<&Value>) -> Value {
    let h = Heard { status: status.cloned().unwrap_or(Value::Null), ..Heard::default() };
    state(None, Some(&h), false)
}

/// What the page offers this place at the server, as it is now
fn can(p: Place, c: Option<&Value>, h: &Heard, g: Option<&Game>) -> Value {
    // its VM is off, as far as is known: the game takes nothing then, and only
    // its owner, or a player's packet to an asleep one, brings it up
    let off = c.is_some_and(|c| c["running"] != true) || h.status["vm"] == false || h.silent().is_some();
    let asleep = h.status["asleep"] == true;
    // on its way to another box nothing changes it: its page says how far it is
    if c.is_some_and(|c| c["moving"].is_object()) {
        return json!({ "worlds": may(p, Action::Worlds), "console": may(p, Action::Console), "settings": may(p, Action::Settings), "mods": may(p, Action::Mods), "invite": may(p, Action::Invite) });
    }
    json!({
        "startStop": may(p, Action::StartStop), "start": may(p, Action::StartStop) && (c.is_some() || !off || asleep), "settings": may(p, Action::Settings), "console": may(p, Action::Console),
        "schedule": may(p, Action::Settings) && (h.status["planned"].is_object() || h.plan.is_object()),
        "kick": may(p, Action::KickBan) && g.is_some_and(|g| g.commands.kick.is_some()),
        "ban": may(p, Action::KickBan) && g.is_some_and(|g| g.commands.ban.is_some()),
        "say": may(p, Action::KickBan) && g.is_some_and(|g| g.commands.say.is_some()),
        // the owner's device signs the invite list, and the guests' book knows its owner alone
        "invite": may(p, Action::Invite) && c.is_some(),
        "mods": may(p, Action::Mods), "modsNow": may(p, Action::Mods) && !off,
        "worlds": may(p, Action::Worlds), "backUp": may(p, Action::Worlds) && !off, "rollBack": may(p, Action::Worlds) && (c.is_some() || !off),
        "chipIn": may(p, Action::ChipIn) && p != Place::Owner, "delete": may(p, Action::Delete),
        // a packet wakes an asleep one, and nothing else: one that was stopped is started
        "join": may(p, Action::Join), "up": h.status["vm"] == true,
    })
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
    // null: its game does not say who is on
    let online = if h.players.is_object() { h.players["players"].clone() } else { json!([]) };
    json!({
        "id": k.id, "name": k.name, "thing": k.thing, "game": game, "owner": k.owner,
        "state": state(c, Some(h), joining),
        "address": address,
        "port": g.map(|g| port(g, form)).unwrap_or(0),
        "settings": form,
        "secrets": if may(p, Action::Secrets) { h.settings["secrets"].clone() } else { Value::Null },
        // why no guest can join it now, in words (null: they can)
        "guestsClosed": h.settings["guests_closed"],
        "autoStop": h.settings["auto_stop"]["enabled"].as_bool().unwrap_or(true),
        "autoStopMins": h.settings["auto_stop"]["after_secs"].as_u64().map(|s| s / 60).unwrap_or(15),
        // what its box could set, and its own files say as yet
        "unset": h.settings["unset"],
        "backupMins": h.settings["backup_every_secs"].as_u64().map(|s| s / 60).unwrap_or(15),
        "updateOnStart": h.settings["update_on_start"] == true,
        "configured": !h.settings.is_null() || h.status["waiting"].is_null(),
        "online": online,
        // whether its game can be asked who is on
        "counts": g.is_some_and(|g| g.commands.list.is_some()),
        "invited": players.iter().map(|(id, name, guest)| json!({ "id": id, "name": name, "guest": guest })).collect::<Vec<_>>(),
        "mods": mods_shown(g, &h.mods),
        "backups": h.backups["backups"].as_array().cloned().unwrap_or_default(),
        "backupTooLarge": crate::games_worlds::too_large(&h.backups),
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
        // its box did not answer: who plays, the mods and the worlds are not known
        "unheard": h.error.is_some() && h.silent().is_none(),
        "planned": h.status["planned"],
        "plan": h.plan,
        "why": h.error,
        // its system has not answered since its start, in whole minutes
        "silent": h.silent().map(|s| s / 60),
        "can": can(p, c, h, g),
    })
}

impl Games {
    /// The window's `games` command: nothing while locked, and nothing of an
    /// answer whose sitting ended before it was ready
    pub fn handle(&'static self, src: Arc<dyn Source>, a: &Value) -> Result<Value, String> {
        if src.here().is_none() {
            return Err("locked".into());
        }
        let out = self.handled(src.clone(), a);
        if src.here().is_none() {
            return Err("locked".into());
        }
        out
    }

    fn handled(&'static self, src: Arc<dyn Source>, a: &Value) -> Result<Value, String> {
        let id = a["id"].as_str().unwrap_or_default();
        match a["do"].as_str().unwrap_or_default() {
            "servers" => self.servers(&src),
            "agree" => self.agree(&src, id),
            "server" => {
                // Try again: the box is asked now, not when its turn comes
                if a["again"] == true {
                    let _ = self.at(&*src, |st| if let Some(h) = st.heard.get_mut(id) { h.at = 0 });
                }
                self.server(&src, id)
            }
            "create" => self.create(&src, a),
            what @ ("start" | "stop" | "restart") => {
                let k = self.known(&*src, id)?;
                // a game that gave up, in a VM that is on: its runner takes a
                // start only after a stop (those of boxes up to 0.49)
                let failed = self.at(&*src, |st| st.heard.get(id).is_some_and(|h| h.status["vm"] == true && h.status["status"]["status"] == "failed"))?;
                if what == "start" && failed && may(k.place, Action::StartStop) && k.entry.as_ref().is_none_or(|c| c["running"] == true) {
                    self.ask_in_turn(&*src, &k, json!({ "do": "stop" }), CHANGE_WAIT)?;
                    self.ask_in_turn(&*src, &k, json!({ "do": "start" }), CHANGE_WAIT)?;
                    self.at(&*src, |st| st.heard.remove(id))?;
                    return Ok(json!({}));
                }
                if k.entry.is_some() {
                    return self.change(&*src, id, json!({ "id": id, "do": what }), a["anyway"] == true);
                }
                if !may(k.place, Action::StartStop) {
                    return Err("only the server's owner and managers may".into());
                }
                // a manager starts and stops the game; its VM is the owner's,
                // and an asleep one is woken as by any player
                if what == "start" && self.at(&*src, |st| st.heard.get(id).is_some_and(|h| h.status["asleep"] == true))? {
                    return self.join(&src, id);
                }
                if what != "start" {
                    if let Some(late) = self.unsaved(&*src, &k, id) {
                        return Ok(json!({ "unsaved": true, "late": late == Ended::Saved, "cut": late == Ended::Cut, "anyway": false }));
                    }
                }
                if what != "stop" {
                    self.ask(&*src, &k, node_ask(&k.node, json!({ "do": "start" })), CHANGE_WAIT)?;
                }
                self.at(&*src, |st| st.heard.remove(id))?;
                Ok(json!({}))
            }
            what @ ("delete" | "restore" | "purge") => {
                let k = self.known(&*src, id)?;
                k.entry.as_ref().ok_or("only the server's owner may")?;
                self.change(&*src, id, json!({ "id": id, "do": what }), a["anyway"] == true)
            }
            // its box does this itself, and starts it again if it ran
            "rebuild" => {
                if !src.rebuilds() {
                    return Err("a server can't be rebuilt here yet".into());
                }
                let k = self.known(&*src, id)?;
                let running = k.entry.as_ref().ok_or("only the server's owner may")?["running"] == true;
                let anyway = a["anyway"] == true;
                if anyway {
                    self.let_go(id);
                } else if running {
                    if let Some(late) = self.unsaved(&*src, &k, id) {
                        return Ok(json!({ "unsaved": true, "late": late == Ended::Saved, "cut": late == Ended::Cut, "anyway": true }));
                    }
                }
                self.ask(&*src, &k, box_ask(&k.node, json!({ "do": "rebuild" })), LOOK_WAIT).inspect_err(|_| {
                    // it stays as it was, and so does its game
                    if running {
                        let _ = self.ask(&*src, &k, node_ask(&k.node, json!({ "do": "start" })), CHANGE_WAIT);
                    }
                })?;
                self.at(&*src, |st| st.heard.remove(id))?;
                Ok(json!({}))
            }
            // whether it was still waited for: if not, it is ending already
            "dont-wait" => Ok(json!({ "let": self.let_go(id) })),
            // kept on after its game did not say it saved: one that stops
            // late is brought up again
            "keep" => {
                self.let_go(id);
                let k = self.known(&*src, id)?;
                if !may(k.place, Action::StartStop) {
                    return Err("only the server's owner and managers may".into());
                }
                let s = src.clone();
                src.later(Box::new(move || {
                    let _ = self.ask_in_turn(&*s, &k, json!({ "do": "start" }), CHANGE_WAIT);
                }));
                Ok(json!({}))
            }
            "resize" => {
                let k = self.known(&*src, id)?;
                k.entry.as_ref().ok_or("only the server's owner may")?;
                self.change(&*src, id, resize_ask(id, a)?, a["anyway"] == true)
            }
            what @ ("move" | "moveStay" | "moveAgain") => self.moving(&src, id, what),
            "fromBackup" => self.start_from_backup(&src, id),
            "configure" => self.configure(&*src, id, a),
            "schedule" => {
                let k = self.known(&*src, id)?;
                let plan = self.ask(&*src, &k, box_ask(&k.node, json!({ "do": "plan-set", "plan": a["plan"] })), LOOK_WAIT)?;
                self.at(&*src, |st| {
                    st.heard.entry(id.into()).or_default().plan = plan.clone();
                    st.look_again(id);
                })?;
                Ok(json!({ "plan": plan }))
            }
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
                self.at(&*src, |st| st.look_again(id))?;
                Ok(r)
            }
            "uses" => {
                let k = self.known(&*src, id)?;
                self.ask(&*src, &k, box_ask(&k.node, json!({ "do": "now" })), LOOK_WAIT)
            }
            "say" => {
                let k = self.known(&*src, id)?;
                self.ask(&*src, &k, node_ask(&k.node, json!({ "do": "say", "text": a["text"].as_str().unwrap_or_default() })), LOOK_WAIT)
            }
            "modSearch" => self.mod_search(&*src, id, a["q"].as_str().unwrap_or_default()),
            "modNewer" => self.mods_newer(&*src, id),
            "modInstall" => self.mod_install(&*src, id, a["mod"]["project"].as_str().unwrap_or_default()),
            "modAdd" => self.mod_add(&*src, id, a["mod"].as_str().unwrap_or_default()),
            "modCode" => self.mod_code(&*src, id),
            "modDropped" if a["over"] == true => self.mods_put(&*src, id, &src.asked(id), true),
            "worldDropped" => self.world_dropped(&src, id, a["over"] == true),
            "modDropped" => self.mods_put(&*src, id, &src.dropped(), false),
            what @ ("modSwitch" | "modRemove" | "modOrder") => {
                let k = self.known(&*src, id)?;
                let name = a["name"].as_str().unwrap_or_default();
                let req = match what {
                    "modSwitch" => json!({ "do": "mod-switch", "name": name, "on": a["on"] == true }),
                    "modOrder" => json!({ "do": "mod-order", "names": a["names"] }),
                    _ => json!({ "do": "mod-remove", "name": name }),
                };
                self.ask(&*src, &k, node_ask(&k.node, req), LOOK_WAIT)?;
                self.at(&*src, |st| st.look_again(id))?;
                Ok(json!({ "restart": true }))
            }
            "invite" => self.invite(&*src, id, a["who"].as_str().unwrap_or_default()),
            "manager" => self.manager(&*src, id, a["who"].as_str().unwrap_or_default(), a["on"] == true),
            "revoke" => self.revoke(&*src, id, a["who"].as_str().unwrap_or_default()),
            "chipIn" => self.chip_in(&*src, id, a),
            "takeBack" => self.chip_in(&*src, id, &json!({ "memoryMib": 0, "cores": 0 })),
            "join" => self.join(&src, id),
            "backupNow" => self.backup_now(&src, id),
            "rollBack" => self.roll_back(&src, id, a),
            other => Err(format!("{other:?}: not a games action")),
        }
    }

    /// A member added to the owner's invite list, which is then signed again.
    /// `who` is their exact username
    fn invite(&self, src: &dyn Source, id: &str, who: &str) -> Result<Value, String> {
        let k = self.known(src, id)?;
        k.entry.as_ref().ok_or("only the server's owner may")?;
        let who = who.trim();
        let who = src.members().into_iter().find(|(_, name)| name.as_str() == who).and_then(|(id, _)| key32(&id))
            .ok_or("no member has exactly that username. Guests are invited by link")?;
        if who == src.me()?.1 {
            return Err("your own server is yours to join already".into());
        }
        let list: Option<commonty_network::kept::Invites> = src.invites(&k.thing).and_then(|r| serde_json::from_str(r["body"].as_str()?).ok());
        // a first list; never one made over a list this device does not hold
        if list.is_none() && src.players_of(&k.thing).iter().any(|(_, _, guest)| !guest) {
            return Err("this server's invite list has not reached this device yet".into());
        }
        // a manager is let in already
        if !list.is_some_and(|l| l.managers.iter().any(|h| key32(h) == Some(who))) {
            src.change_invites(&k.name, who, Stand::Invited)?;
        }
        self.at(src, |st| st.look_again(id))?;
        Ok(json!({}))
    }

    /// A member on the owner's list made a manager (they start, stop and set
    /// the server), or an invited member again
    fn manager(&self, src: &dyn Source, id: &str, who: &str, on: bool) -> Result<Value, String> {
        let k = self.known(src, id)?;
        k.entry.as_ref().ok_or("only the server's owner may")?;
        let who = key32(who).filter(|w| src.members().contains_key(&hex::encode(w))).ok_or("which member?")?;
        let list: commonty_network::kept::Invites = src
            .invites(&k.thing)
            .and_then(|r| serde_json::from_str(r["body"].as_str()?).ok())
            .ok_or("no invite list for this server yet")?;
        let had = list.invited.iter().chain(&list.managers).any(|h| key32(h) == Some(who));
        if !had {
            return Err("invite them first".into());
        }
        src.change_invites(&k.name, who, if on { Stand::Manager } else { Stand::Invited })?;
        self.at(src, |st| st.look_again(id))?;
        Ok(json!({}))
    }

    /// A member taken off the owner's invite list: the list signed again
    /// without them, which the network then refuses
    fn revoke(&self, src: &dyn Source, id: &str, who: &str) -> Result<Value, String> {
        let k = self.known(src, id)?;
        k.entry.as_ref().ok_or("only the server's owner may")?;
        let who = key32(who).ok_or("which member?")?;
        src.invites(&k.thing).ok_or("no invite list for this server yet")?;
        src.change_invites(&k.name, who, Stand::Off)?;
        self.at(src, |st| st.look_again(id))?;
        Ok(json!({}))
    }

    /// A server stopped outside its page: the controller's answer is the
    /// list's newest word on it
    pub fn stopped(&self, src: &dyn Source, entry: &Value) {
        let _ = self.at(src, |st| {
            let at = st.asked.unwrap_or(0);
            st.changed(at, entry);
        });
    }

    /// The member's servers that run, for Settings, Apps: id and name
    pub fn running(&self, src: &dyn Source) -> Vec<Value> {
        let all = self.at(src, |st| st.games()).unwrap_or_default();
        all.iter().filter(|c| c["running"] == true && c["trashed"].as_u64().unwrap_or(0) == 0).map(|c| json!({ "id": c["id"], "name": c["name"] })).collect()
    }

    /// As a page's Stop, for each: one whose game has not said it saved is
    /// left running, and said
    pub fn stop_all(&'static self, src: &Arc<dyn Source>, ids: &[String]) -> Result<(), String> {
        let mut left = 0;
        for id in ids {
            left += usize::from(self.handle(src.clone(), &json!({ "do": "stop", "id": id }))?["unsaved"] == true);
        }
        match left {
            0 => Ok(()),
            _ => Err("a game has not confirmed that it saved, so its server is still running: stop it from its page".into()),
        }
    }

    fn let_go(&self, id: &str) -> bool {
        self.waits.lock().unwrap_or_else(|p| p.into_inner()).remove(id).is_some()
    }

    // a box answers one ask of a server at a time, with one more waiting: an
    // ask it has no place for is put again
    fn ask_in_turn(&self, src: &dyn Source, k: &Known, req: Value, wait: Duration) -> Result<Value, String> {
        let until = src.now() + wait.as_secs();
        loop {
            let left = Duration::from_secs(until.saturating_sub(src.now()));
            match self.ask(src, k, node_ask(&k.node, req.clone()), left) {
                Err(e) if e.contains("busy") && src.now() + 1 < until => src.sleep(Duration::from_secs(1)),
                r => return r,
            }
        }
    }

    // the game stopped its own way, by its box's word: its world is on the
    // server's disk. A box that says nothing is given up on sooner than a
    // game that saves
    fn saved(&self, src: &dyn Source, k: &Known) -> Ended {
        let none_runs = |e: &str| NONE_RUNS.contains(&e);
        match self.ask(src, k, node_ask(&k.node, json!({ "do": "status" })), HEAR_WAIT) {
            Err(e) if none_runs(&e) => return Ended::Saved,
            Err(e) if !e.contains("busy") => return Ended::Unsaid,
            _ => {}
        }
        match self.ask_in_turn(src, k, json!({ "do": "stop" }), SAVE_WAIT) {
            Err(e) if none_runs(&e) => Ended::Saved,
            Ok(v) if v["status"]["status"] == "stopped" => if v["itself"] == false { Ended::Cut } else { Ended::Saved },
            _ => Ended::Unsaid,
        }
    }

    // None once the game has saved and its server may end; else what is known
    // of it, which can be that it saved after it was let go of
    fn unsaved(&self, src: &dyn Source, k: &Known, id: &str) -> Option<Ended> {
        let mine = Arc::new(());
        self.waits.lock().unwrap_or_else(|p| p.into_inner()).insert(id.to_string(), mine.clone());
        let saved = self.saved(src, k);
        let mut waits = self.waits.lock().unwrap_or_else(|p| p.into_inner());
        let held = waits.get(id).is_some_and(|w| Arc::ptr_eq(w, &mine));
        if held {
            waits.remove(id);
        }
        if held && saved == Ended::Saved { None } else { Some(saved) }
    }

    fn change(&self, src: &dyn Source, id: &str, ask: Value, anyway: bool) -> Result<Value, String> {
        // the box powering a server off does not ask its game to save: the
        // game is stopped its own way first. One that has not said so ends
        // only once the person, asked, says to go on (`anyway`). A
        // resize of a running server restarts it
        let ends = matches!(ask["do"].as_str(), Some("stop" | "restart" | "delete" | "resize"));
        let starts = ask["do"] == "start";
        let server = if ends || starts { self.known(src, id).ok() } else { None };
        let told = server.as_ref().filter(|k| ends && !anyway && k.entry.as_ref().is_some_and(|c| c["running"] == true));
        if anyway {
            self.let_go(id);
        }
        if let Some(late) = told.and_then(|k| self.unsaved(src, k, id)) {
            return Ok(json!({ "unsaved": true, "late": late == Ended::Saved, "cut": late == Ended::Cut, "anyway": true }));
        }
        let c = src.controller("game-change", &ask).map_err(said).inspect_err(|_| {
            // the server stays as it was, and so does its game
            if let Some(k) = told {
                let _ = self.ask(src, k, node_ask(&k.node, json!({ "do": "start" })), CHANGE_WAIT);
            }
        })?;
        // a VM still up with its game stopped (a manager's stop) is left so by
        // the box; one that was off brings its game up with it
        if let Some(k) = server.as_ref().filter(|_| starts) {
            let _ = self.ask(src, k, node_ask(&k.node, json!({ "do": "start" })), LOOK_WAIT);
        }
        self.at(src, |st| {
            st.changed(src.now(), &c);
            st.heard.remove(id);
        })?;
        self.save(src);
        Ok(json!({ "id": id, "state": state(Some(&c), None, false) }))
    }

    /// Start, from the ribbon: the server made at the controller with the
    /// catalogue's cores, memory and disk, then its settings given to its
    /// box once it is placed there
    fn create(&'static self, src: &Arc<dyn Source>, a: &Value) -> Result<Value, String> {
        let (me, _) = src.me()?;
        self.load(src, &me);
        let g = catalogue().game(a["game"].as_str().unwrap_or_default()).ok_or("a game from the library")?;
        self.make(src, g, settings_ask(&g.id, a)?, a["placement"].as_str().unwrap_or("any"), a["name"].as_str().unwrap_or_default())
    }

    pub(crate) fn make(&'static self, src: &Arc<dyn Source>, g: &Game, settings: Value, place: &str, name: &str) -> Result<Value, String> {
        let key = src.ssh_key()?;
        let mut id = [0u8; 8];
        getrandom::getrandom(&mut id).map_err(|e| e.to_string())?;
        let id = hex::encode(id);
        let mut tries = 0;
        let c = loop {
            let mut ending = [0u8; 3];
            getrandom::getrandom(&mut ending).map_err(|e| e.to_string())?;
            match src.controller("game-create", &create_ask(&id, &named(g, name, ending), g, place, &key)) {
                // a computer of theirs has that very name
                Err(e) if e.contains("by that name already") && tries < 4 => tries += 1,
                Ok(c) => break c,
                Err(e) => {
                    let list = src.controller("games", &Value::Null).unwrap_or_default();
                    return Err(refused(e, g, place == "mine", &list));
                }
            }
        };
        let form = Form { since: src.now(), number: next_number(src.now(), &Value::Null), settings };
        self.at(&**src, |st| {
            st.changed(src.now(), &c);
            st.configuring.insert(id.clone(), form);
        })?;
        self.save(&**src);
        self.configure_later(src, &id);
        Ok(json!({ "id": id, "name": c["name"], "game": g.id, "owner": Value::Null, "state": state(Some(&c), None, false) }))
    }

    // the new server's settings, tried on its box until it has the server
    fn configure_later(&'static self, src: &Arc<dyn Source>, id: &str) {
        let (s, id) = (src.clone(), id.to_string());
        src.later(Box::new(move || loop {
            let Ok(Some(form)) = self.at(&*s, |st| st.configuring.get(&id).cloned()) else { return };
            if form.over(s.now()) {
                return self.form_done(&*s, &id, form.number);
            }
            match self.known(&*s, &id).and_then(|k| self.give(&*s, &k, form.number, &form.settings)) {
                Ok(shown) => {
                    let _ = self.at(&*s, |st| st.heard.entry(id.clone()).or_default().settings = shown);
                    return self.form_done(&*s, &id, form.number);
                }
                Err(e) if e == NEWER => return self.form_done(&*s, &id, form.number),
                Err(_) => {}
            }
            // the box takes the order within seconds; the list says where
            if self.at(&*s, |st| st.asked = None).is_err() {
                return;
            }
            self.list_later(&s);
            s.sleep(Duration::from_secs(3));
        }));
    }

    // a form its box has, or that ran out, goes from the disk at once: read
    // again after a restart it would be given again
    fn form_done(&self, src: &dyn Source, id: &str, number: u64) {
        let _ = self.at(src, |st| {
            if st.configuring.get(id).is_some_and(|f| f.number <= number) {
                st.configuring.remove(id);
            }
        });
        self.save(src);
    }

    // a server's settings given to its box, which takes no form older than
    // the one it has. A box of before the numbers knows no such word
    pub(crate) fn give(&self, src: &dyn Source, k: &Known, number: u64, settings: &Value) -> Result<Value, String> {
        let mut settings = settings.clone();
        loop {
            let ask = |v: Value| self.ask(src, k, box_ask(&k.node, v), LOOK_WAIT);
            let r = match ask(json!({ "do": "configure", "settings": settings, "number": number })) {
                Err(e) if e.contains("unknown field `number`") => ask(json!({ "do": "configure", "settings": settings })),
                r => r,
            };
            // a setting this box does not know yet: the server gets the others
            let Err(e) = &r else { return r };
            let Some(form) = settings["settings"].as_object_mut() else { return r };
            let Some(var) = form.keys().find(|v| *e == format!("{v} cannot be set")).cloned() else { return r };
            form.remove(&var);
        }
    }

    /// Settings saved on the server's box; a running server is to start again
    /// to take them (its VM's start is when the box hands the runner its spec)
    fn configure(&self, src: &dyn Source, id: &str, a: &Value) -> Result<Value, String> {
        let k = self.known(src, id)?;
        if !may(k.place, Action::Settings) {
            return Err("only the server's owner and managers may".into());
        }
        let game = if k.game.is_empty() { self.at(src, |st| st.game_heard(id))? } else { k.game.clone() };
        let settings = settings_ask(&game, a)?;
        let number = self.at(src, |st| {
            let waiting = st.configuring.get(id).map_or(0, |f| f.number + 1);
            next_number(src.now(), &st.heard.get(id).map(|h| h.settings.clone()).unwrap_or_default()).max(waiting)
        })?;
        let shown = self.give(src, &k, number, &settings).map_err(|e| {
            if e == NEWER { "its settings were changed on another device: look at them again first".to_string() } else { e }
        })?;
        self.at(src, |st| st.heard.entry(id.into()).or_default().settings = shown)?;
        self.form_done(src, id, number);
        let running = k.entry.as_ref().is_some_and(|c| c["running"] == true && c["trashed"].as_u64().unwrap_or(0) == 0);
        // the page restarts it, as its Restart does
        Ok(json!({ "restart": running }))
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
        self.at(src, |st| {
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
        })?;
        self.save(src);
        Ok(json!({ "stopped": r["stopped"] == true }))
    }

    /// Join: a packet to the server's address over this device's network,
    /// which wakes it if it is asleep; the page shows it starting until it
    /// says it runs
    fn join(&'static self, src: &Arc<dyn Source>, id: &str) -> Result<Value, String> {
        let k = self.known(&**src, id)?;
        let (heard, form) = self.at(&**src, |st| (st.game_heard(id), st.form_heard(id)))?;
        let game = if k.game.is_empty() { heard } else { k.game.clone() };
        let port = catalogue().game(&game).map(|g| port(g, &form)).filter(|p| *p != 0).unwrap_or(1);
        let address = format!("{}.internal", k.node);
        src.poke(&address, port)?;
        self.at(&**src, |st| {
            st.joining.insert(id.into(), src.now());
            if let Some(h) = st.heard.get_mut(id) {
                h.at = 0;
            }
        })?;
        self.look_later(src, id, true);
        Ok(json!({ "joining": true }))
    }

    pub(crate) fn mods_of(&self, src: &dyn Source, k: &Known) -> Result<(&'static Game, &'static commonty_games_core::catalogue::Mods), String> {
        let game = if k.game.is_empty() { self.at(src, |st| st.game_heard(&k.id))? } else { k.game.clone() };
        let g = catalogue().game(&game).ok_or("a game the library does not know")?;
        Ok((g, g.mods.as_ref().ok_or("this game takes no mods")?))
    }

    fn mod_search(&self, src: &dyn Source, id: &str, q: &str) -> Result<Value, String> {
        use commonty_games_mods::{ficsit, modrinth, thunderstore, vintage};
        let k = self.known(src, id)?;
        let (_, m) = self.mods_of(src, &k)?;
        let get = |url: &str| -> Result<Value, String> { serde_json::from_slice(&src.mods_get(url)?).map_err(|_| "the mod source said something else".to_string()) };
        let found = match m.source {
            ModSource::Modrinth if m.loader.is_none() => {
                let form = self.at(src, |st| st.form_heard(id))?;
                let (loader, gv) = self.pack_runs_on(src, &form)?;
                modrinth::search(&get(&modrinth::search_url(q, Some(&loader), Some(&gv), false))?)
            }
            ModSource::Modrinth => modrinth::search(&get(&modrinth::search_url(q, m.loader.as_deref(), None, false))?),
            ModSource::Thunderstore => thunderstore::search(&get(&thunderstore::search_url(m.community.as_deref().unwrap_or_default(), q))?),
            ModSource::Ficsit => {
                let build = self.game_build(&self.mods_on(src, &k)?)?;
                ficsit::search(&get(&ficsit::search_url(q))?, &build)
            }
            ModSource::Files if m.found == Some(FoundAt::VintageStory) => vintage::search(&get(&vintage::search_url(q))?),
            ModSource::Files => return Err("this game's mods come as files: drop one here".into()),
            ModSource::Ids => return Err("this game's mods are added by id".into()),
        }
        .map_err(|e| e.to_string())?;
        Ok(json!(found.iter().take(20).map(|f| json!({ "project": f.project, "name": f.name, "summary": f.summary, "downloads": f.downloads })).collect::<Vec<_>>()))
    }

    /// What the server's box says of its mods now
    pub(crate) fn mods_on(&self, src: &dyn Source, k: &Known) -> Result<Value, String> {
        self.ask(src, k, node_ask(&k.node, json!({ "do": "mods" })), LOOK_WAIT).map_err(|e| {
            if e.contains(NO_MODS_THERE) { "this server was made before mods for this game: its Mods tab says how it gets them".into() } else { e }
        })
    }

    // the build of the game its server says is installed
    fn game_build(&self, on: &Value) -> Result<String, String> {
        on["build"].as_str().map(String::from).ok_or_else(|| "this server's version of the game can't be read, so no mod was added and nothing on it changed. If it has never run, start it once".into())
    }

    // the loader and Minecraft version of a Modrinth modpack's server: those
    // of the pack its settings name, found as its install script finds it
    fn pack_runs_on(&self, src: &dyn Source, form: &Value) -> Result<(String, String), String> {
        use commonty_games_mods::modrinth;
        let set = |k: &str| form[k].as_str().map(str::trim).unwrap_or_default().to_string();
        let (pack, version) = (set("PROJECT_ID"), set("VERSION_ID"));
        if pack.is_empty() {
            return Err("set the server's modpack in Settings first".into());
        }
        // a pack uploaded by hand
        if pack == "zip" {
            return Err("this server's modpack is not from Modrinth: drop a mod's file here".into());
        }
        let get = |url: &str| -> Result<Value, String> { serde_json::from_slice(&src.mods_get(url)?).map_err(|_| "Modrinth said something else".to_string()) };
        let version = if version.is_empty() || version == "latest" {
            get(&modrinth::project_url(&pack))?["versions"].as_array().and_then(|v| v.last()?.as_str().map(String::from)).ok_or("Modrinth lists no version of this server's modpack")?
        } else {
            version
        };
        modrinth::runs_on(&get(&modrinth::version_url(&version))?).map_err(|e| e.to_string())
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

    /// The loader and Minecraft version a server's mods are for
    pub(crate) fn mods_run_on(&self, src: &dyn Source, id: &str, g: &Game, m: &Mods) -> Result<(String, String), String> {
        let form = self.at(src, |st| st.form_heard(id))?;
        match m.loader.clone() {
            Some(l) => Ok((l, self.game_version(src, g, &form)?)),
            None => self.pack_runs_on(src, &form),
        }
    }

    /// What Modrinth said a file is; None: not asked yet
    #[allow(clippy::option_option)]
    pub(crate) fn mod_file(&self, src: &dyn Source, sum: &str) -> Result<Option<Option<(String, String)>>, String> {
        self.at(src, |st| st.files.get(sum).cloned())
    }

    pub(crate) fn keep_mod_file(&self, src: &dyn Source, sum: &str, is: Option<(String, String)>) -> Result<(), String> {
        self.at(src, |st| { st.files.insert(sum.into(), is); })
    }

    /// A mod and what it requires, from its source, checked, and put in the
    /// server's mod folder; the server asks to be restarted. An older version
    /// of one of them that is there already gives its place to the new one; a
    /// required one that is there and no older stays
    fn mod_install(&self, src: &dyn Source, id: &str, project: &str) -> Result<Value, String> {
        use commonty_games_mods::{check, ficsit, modrinth, thunderstore, vintage, with_dependencies, Error};
        let (k, m, on) = self.mods_open(src, id)?;
        let mut held = self.mods_held(src, &k, m, &on)?;
        // read already, to see what it requires
        let mut here: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut lists = BTreeMap::new();
        let (g, _) = self.mods_of(src, &k)?;
        let get = |url: &str| -> Result<Value, Error> { serde_json::from_slice(&src.mods_get(url).map_err(Error::Network)?).map_err(|_| Error::Answer("not JSON")) };
        let mut files = match m.source {
            ModSource::Modrinth => {
                let (loader, gv) = self.mods_run_on(src, id, g, m)?;
                with_dependencies(project, &mut |p| {
                    let all = get(&modrinth::versions_url(p, &loader, &gv))?;
                    let picked = modrinth::pick(p, &all, &loader, &gv);
                    lists.insert(p.to_string(), held.of(p).map(|h| (h.version.clone(), modrinth::against(&all, &loader, &gv, &h.version))).collect::<BTreeMap<_, _>>());
                    picked
                })
            }
            ModSource::Thunderstore => with_dependencies(project, &mut |p| thunderstore::pick(&get(&thunderstore::package_url(p).ok_or(Error::Answer("a package name"))?)?)),
            ModSource::Ficsit => {
                let build = self.game_build(&on)?;
                let held: Vec<(String, String)> = on["mods"].as_array().into_iter().flatten()
                    .filter_map(|m| Some((m["name"].as_str()?.to_string(), m["version"].as_str().unwrap_or_default().to_string()))).collect();
                ficsit::choose(project, &held, &build, &mut |r| ficsit::read(&get(&ficsit::mods_url(r))?))
            }
            ModSource::Files if m.found == Some(FoundAt::VintageStory) => {
                if on["files"] != true {
                    return Err("this server was made before mods for this game: its Mods tab says how it gets them".into());
                }
                let form = self.at(src, |st| st.form_heard(id))?;
                let game = form["RELEASE_VERSION"].as_str().map(str::trim).filter(|v| !v.is_empty() && *v != "latest");
                with_dependencies(project, &mut |p| {
                    let (f, all) = vintage::pick(&get(&vintage::mod_url(p).ok_or(Error::Answer("a mod's name"))?)?, game)?;
                    // a mod there is known by the name of one of its files
                    let at = all.iter().position(|a| a.1 == f.version).unwrap_or(0);
                    let mut stands = BTreeMap::new();
                    for (n, (name, version)) in all.iter().enumerate().filter(|(_, a)| held.all.contains_key(&a.0) && !lists.contains_key(&f.project)) {
                        held.known.push(crate::games_mods::Held { name: name.clone(), project: f.project.clone(), version: version.clone() });
                        stands.insert(version.clone(), at.cmp(&n));
                    }
                    lists.entry(f.project.clone()).or_insert(stands);
                    let bytes = src.mods_get(&f.url).map_err(Error::Network)?;
                    let deps = crate::games_mods::modinfo(&bytes).map(|i| vintage::requires(&i)).unwrap_or_default();
                    here.insert(f.url.clone(), bytes);
                    Ok((f, deps))
                })
            }
            ModSource::Files => return Err("this game's mods come as files: drop one here".into()),
            ModSource::Ids => return Err("this game's mods are added by id".into()),
        }
        .map_err(|e| e.to_string())?;
        // one asked for by its number and required by its name is one
        if let Some(asked) = files.pop() {
            files.retain(|f| f.project != asked.project);
            files.push(asked);
        }
        let mut seen = std::collections::BTreeSet::new();
        files.retain(|f| seen.insert(f.project.clone()));
        // each with the older ones it takes the place of
        let mut instead: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if m.source != ModSource::Ficsit {
            files.retain(|f| match held.place_for(f, lists.get(&f.project)) {
                Some(old) => instead.insert(f.file_name.clone(), old).is_none(),
                None => false,
            });
        }
        if files.is_empty() {
            return Err("it is on this server already, and there is no newer version for it".into());
        }
        // all of it is here before any of it goes
        let mut whole = vec![];
        for f in &files {
            let bytes = match here.remove(&f.url) {
                Some(b) => b,
                None => src.mods_get(&f.url)?,
            };
            check(f, &bytes).map_err(|e| e.to_string())?;
            if bytes.len() > MOD_MOST && on["pieces"] != true {
                return Err(format!("{} is larger than the 6 MB its box takes before its update", f.name));
            }
            whole.push(bytes);
        }
        let (mut installed, mut updated) = (vec![], vec![]);
        for (f, bytes) in files.iter().zip(&whole) {
            // ficsit.app's take the place of an older one by its name
            let old = instead.get(&f.file_name).map(Vec::as_slice).unwrap_or_default();
            let over = if m.source == ModSource::Ficsit || !old.is_empty() { Over::Added } else { Over::None };
            if let Err(e) = self.mod_update(src, &k, (f, bytes), (on["pieces"] == true, over), (old, &held)) {
                self.at(src, |st| st.look_again(id))?;
                // what came along for one the box refuses does not stay alone
                for name in installed.iter().map(|n: &String| n.trim_end_matches(".zip")).filter(|n| !on["mods"].as_array().into_iter().flatten().any(|m| m["name"] == *n)) {
                    let _ = self.ask(src, &k, node_ask(&k.node, json!({ "do": "mod-remove", "name": name })), LOOK_WAIT);
                }
                return Err(e);
            }
            if old.is_empty() { &mut installed } else { &mut updated }.push(f.file_name.clone());
        }
        self.at(src, |st| st.look_again(id))?;
        Ok(json!({ "restart": true, "installed": installed, "updated": updated }))
    }

    /// A mod the game's server fetches itself, by its id or its page's address
    fn mod_add(&self, src: &dyn Source, id: &str, text: &str) -> Result<Value, String> {
        use commonty_games_mods::named;
        let (k, m, on) = self.mods_open(src, id)?;
        let site = m.ids.as_ref().ok_or("this game's mods are not added by id")?.site;
        if on["ids"] != true {
            return Err("this server was made before mods for this game: its Mods tab says how it gets them".into());
        }
        let (mod_id, mut title) = named::read(site, text)?;
        let mut names = vec![];
        if site == Site::Steam {
            let (g, _) = self.mods_of(src, &k)?;
            // Steam away keeps nothing out; Steam saying it is no mod of this game does
            let said = src.steam_item(&mod_id).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
            match said.map(|v| named::item(&v, g.steam.game)) {
                Some(Ok(i)) => (title, names) = (i.title, i.names),
                Some(Err(e @ (commonty_games_mods::Error::NoItem | commonty_games_mods::Error::OtherGame))) => return Err(e.to_string()),
                _ => {}
            }
        }
        self.ask(src, &k, node_ask(&k.node, json!({ "do": "mod-id", "mod": mod_id, "title": title, "names": names })), LOOK_WAIT)?;
        self.look_soon(src, id)?;
        Ok(json!({ "restart": true }))
    }

    // a server whose mods this member may change, and what is on it now
    pub(crate) fn mods_open(&self, src: &dyn Source, id: &str) -> Result<(Known, &'static Mods, Value), String> {
        let k = self.known(src, id)?;
        if !may(k.place, Action::Mods) {
            return Err("only the server's owner and managers may".into());
        }
        let (_, m) = self.mods_of(src, &k)?;
        let on = self.mods_on(src, &k)?;
        Ok((k, m, on))
    }

    pub(crate) fn look_soon(&self, src: &dyn Source, id: &str) -> Result<(), String> {
        self.at(src, |st| st.look_again(id))
    }

    /// One mod file to the server's box, in pieces where it takes them
    pub(crate) fn mod_send(&self, src: &dyn Source, k: &Known, name: &str, bytes: &[u8], pieces: bool, over: Over) -> Result<Value, String> {
        self.mod_send_instead(src, k, name, bytes, (pieces, over), &[])
    }

    /// The same, in the place of the mods named
    pub(crate) fn mod_send_instead(&self, src: &dyn Source, k: &Known, name: &str, bytes: &[u8], (pieces, over): (bool, Over), instead: &[String]) -> Result<Value, String> {
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        if !pieces {
            if bytes.len() > MOD_MOST {
                return Err(format!("{name} is larger than the 6 MB its box takes before its update"));
            }
            return self.ask(src, k, node_ask(&k.node, json!({ "do": "mod-install", "name": name, "bytes_b64": b64(bytes) })), CHANGE_WAIT);
        }
        let sha256 = commonty_games_mods::sha256(bytes);
        let mut said = Value::Null;
        let last = bytes.len().div_ceil(MOD_PIECE).max(1) - 1;
        for n in 0..=last {
            let at = n * MOD_PIECE;
            let piece = &bytes[at..bytes.len().min(at + MOD_PIECE)];
            let mut ask = json!({ "do": "mod-write", "name": name, "offset": at, "bytes_b64": b64(piece), "end": n == last, "sha256": sha256, "replace": over != Over::None });
            if over == Over::Laid {
                ask["over"] = json!(true);
            }
            if !instead.is_empty() {
                ask["instead"] = json!(instead);
            }
            said = self.ask(src, k, node_ask(&k.node, ask), CHANGE_WAIT)?;
        }
        Ok(said)
    }
}

impl Games {
    /// The member's own servers, out of Trash, by id
    pub fn owned(&self, src: &dyn Source) -> Vec<String> {
        let all = self.at(src, |st| st.games()).unwrap_or_default();
        all.iter().filter(|c| c["trashed"].as_u64().unwrap_or(0) == 0).filter_map(|c| c["id"].as_str().map(String::from)).collect()
    }

    /// Whether a pass taking backups into storage is due
    pub fn worlds_due(&self, src: &dyn Source) -> bool {
        let every = crate::games_worlds::PASS_EVERY;
        self.at(src, |st| !st.taking && src.now() >= st.passed.saturating_add(every)) == Ok(true)
    }

    /// The member's servers that move, by id
    pub(crate) fn under_move(&self, src: &dyn Source) -> Vec<String> {
        let all = self.at(src, |st| st.games()).unwrap_or_default();
        all.iter().filter(|c| c["moving"].is_object()).filter_map(|c| c["id"].as_str().map(String::from)).collect()
    }

    pub(crate) fn carrying<R>(&self, src: &dyn Source, f: impl FnOnce(&mut BTreeMap<String, Option<String>>) -> R) -> Option<R> {
        self.at(src, |st| f(&mut st.carrying)).ok()
    }

    /// What the controller said of a server's move is the list's newest word
    pub(crate) fn moved_on(&self, src: &dyn Source, id: &str, c: &Value) -> Result<(), String> {
        self.at(src, |st| {
            st.changed(src.now(), c);
            st.look_again(id);
        })?;
        self.save(src);
        Ok(())
    }

    /// The kept world a new server waits for
    pub(crate) fn to_put(&self, src: &dyn Source, id: &str) -> Option<(String, String)> {
        self.at(src, |st| st.putting.get(id).cloned()).ok().flatten()
    }

    pub(crate) fn put_kept(&self, src: &dyn Source, id: &str, world: Option<(String, String)>) {
        let _ = self.at(src, |st| match world {
            Some(w) => st.putting.insert(id.into(), w),
            None => st.putting.remove(id),
        });
        self.save(src);
    }

    pub fn list_asked(&self, src: &dyn Source) -> Option<u64> {
        self.at(src, |st| st.asked).ok().flatten()
    }

    pub fn list_heard(&self, src: &dyn Source, answer: Result<Value, String>) {
        let _ = self.at(src, |st| st.listed(src.now(), answer));
    }

    pub fn take_start(&self, src: &dyn Source) -> bool {
        self.at(src, |st| !std::mem::replace(&mut st.taking, true)) == Ok(true)
    }

    pub fn took(&self, src: &dyn Source, id: &str, why: Option<String>) {
        let _ = self.at(src, |st| {
            match why {
                Some(e) => st.took.insert(id.to_string(), e),
                None => st.took.remove(id),
            };
            // the page reads the kept worlds again
            if let Some(h) = st.heard.get_mut(id) {
                h.at = 0;
            }
        });
    }

    pub fn take_end(&self, src: &dyn Source) {
        let _ = self.at(src, |st| {
            st.taking = false;
            st.passed = src.now();
        });
    }

    pub(crate) fn settings_heard(&self, src: &dyn Source, id: &str) -> Value {
        self.at(src, |st| st.heard.get(id).map(|h| h.settings.clone()).unwrap_or_default()).unwrap_or_default()
    }

    pub fn roll_start(&self, src: &dyn Source, id: &str) -> bool {
        self.at(src, |st| {
            let under_way = st.rolling.get(id).is_some_and(Option::is_none);
            if !under_way {
                st.rolling.insert(id.to_string(), None);
            }
            !under_way
        }) == Ok(true)
    }

    pub fn roll_end(&self, src: &dyn Source, id: &str, why: Option<String>) {
        let _ = self.at(src, |st| {
            match why {
                Some(e) => st.rolling.insert(id.to_string(), Some(e)),
                None => st.rolling.remove(id),
            };
            if let Some(h) = st.heard.get_mut(id) {
                h.at = 0;
            }
        });
    }

    /// The account's servers, for the backups pass: the list as last heard
    pub fn load_for(&'static self, src: &Arc<dyn Source>) -> Result<(), String> {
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

type Sealer = dyn commonty_storage::keys::DeviceKey;

fn keep_sealed(dir: &std::path::Path, key: &Sealer, bytes: &[u8]) -> Result<(), String> {
    let sealed = commonty_storage::keys::seal_to(&key.seal_public(), bytes).map_err(|e| e.to_string())?;
    commonty_storage::boxes::atomic_write(dir, KEPT, &sealed, None).map_err(|e| e.to_string())
}

// None only when there is none
fn read_sealed(dir: &std::path::Path, key: &Sealer) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(dir.join(KEPT)) {
        Ok(b) => key.unseal(&b).map(Some).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// At each unlock: a list under the earlier name is sealed, and goes as soon
/// as the sealed one reads back the same. A newer sealed one
/// stays as it is
pub fn seal_before(dir: &std::path::Path, key: &Sealer) -> Result<(), String> {
    let before = dir.join(KEPT_BEFORE);
    let plain = match std::fs::read(&before) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    if read_sealed(dir, key)?.is_none() {
        keep_sealed(dir, key, &plain)?;
        if read_sealed(dir, key)?.as_deref() != Some(&plain[..]) {
            return Err("the sealed list does not read back".into());
        }
    }
    std::fs::remove_file(&before).map_err(|e| e.to_string())
}

/// The device's own source: its controller calls, its transport to the
/// boxes, its network records and network
pub struct Live {
    sitting: Option<Sitting>,
    blocked: Vec<[u8; 32]>,
    agrees: Option<Agrees>,
}

/// How a yes to an invitation is kept: Friends' to do (people.md)
pub type Agrees = Box<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

impl Live {
    /// For the sitting the device is in; while locked it answers nothing
    pub fn new(device: &Device) -> Live {
        Live { sitting: device.this_sitting(), blocked: vec![], agrees: None }
    }

    /// The same, knowing whom this person blocked
    pub fn without(self, blocked: Vec<[u8; 32]>) -> Live {
        Live { blocked, ..self }
    }

    /// The same, for the window: a yes is kept by `agrees`
    pub fn agreeing(self, agrees: Agrees) -> Live {
        Live { agrees: Some(agrees), ..self }
    }

    // each server others invited this account to, and whether it is on it.
    // Nothing until that is known
    fn everyones(&self) -> Vec<(Invited, bool)> {
        let Ok(d) = self.on() else { return vec![] };
        let (Ok((_, account)), Some(k)) = (self.me(), d.privnet.held()) else { return vec![] };
        let Ok(device) = d.with_client(|c| Ok(c.device_key().public())) else { return vec![] };
        let facts = k.facts(commonty_app_device::device::now());
        let all = invited_from(&facts, &account, &device);
        all.into_iter().filter_map(|i| d.privnet.lets(&facts.orgs, &i.owner_key, &i.thing).map(|on| (i, on))).collect()
    }

    // the device, while that sitting stands
    fn on(&self) -> Result<&Device, String> {
        self.sitting.as_ref().filter(|s| s.now()).map(Sitting::device).ok_or_else(|| "locked".to_string())
    }
}

impl Source for Live {
    fn blocked(&self) -> Vec<[u8; 32]> {
        self.blocked.clone()
    }

    fn me(&self) -> Result<(String, [u8; 32]), String> {
        let d = self.on()?;
        let b = d.bound().filter(|b| !b.joining).ok_or("not signed in")?;
        let account = b.key().ok_or("account.json is damaged")?;
        Ok((b.username, account))
    }

    fn controller(&self, op: &str, payload: &Value) -> Result<Value, String> {
        let d = self.on()?;
        let control = commonty_app_device::control::Control::from_fleet()?;
        let key = d.with_client(|c| Ok(c.device_key()))?;
        let device = hex::encode(key.public());
        let answer = control.call(&|m| key.sign(m), &device, op, payload.to_string())?;
        serde_json::from_str(&answer).map_err(|e| e.to_string())
    }

    fn ask(&self, carrier: &[u8; 32], ask: &Value, wait: Duration) -> Result<Value, String> {
        let d = self.on()?;
        let (addr, t, rt) = d.with_client(|cl| d.net.box_dial_key(cl, carrier).ok_or_else(|| away::no_answer("not connected to the fleet")))?;
        let line = ask.to_string();
        let got = commonty_app_device::net::off_runtime(|| rt.block_on(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            tokio::time::timeout(wait, async {
                let conn = t.dial(&addr, commonty_storage_net::game::ALPN).await.map_err(away::no_answer)?;
                let mut s = conn.open().await.map_err(away::no_answer)?;
                s.send.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
                s.send.shutdown().await.map_err(|e| e.to_string())?;
                let mut out = Vec::new();
                (&mut s.recv).take(10 << 20).read_to_end(&mut out).await.map_err(|e| e.to_string())?;
                Ok::<_, String>(out)
            })
            .await
            .map_err(|_| away::no_answer("its box did not answer"))?
        }))?;
        let v: Value = serde_json::from_slice(&got).map_err(|_| "its box said something else".to_string())?;
        match v.get("ok") {
            Some(ok) => Ok(ok.clone()),
            None => Err(v["error"].as_str().unwrap_or("its box refused").to_string()),
        }
    }

    fn invited(&self) -> Vec<Invited> {
        self.everyones().into_iter().filter(|(_, on)| *on).map(|(i, _)| i).collect()
    }

    fn offers(&self) -> Vec<Invited> {
        self.everyones().into_iter().filter(|(_, on)| !on).map(|(i, _)| i).collect()
    }

    fn agree(&self, thing: &str) -> Result<(), String> {
        self.on()?;
        self.agrees.as_ref().ok_or("not from here")?(thing)
    }

    fn players_of(&self, thing: &str) -> Vec<(String, String, bool)> {
        self.on().ok().and_then(|d| d.privnet.held()).map(|k| players_from(&k.facts(commonty_app_device::device::now()), thing)).unwrap_or_default()
    }

    fn names(&self) -> BTreeMap<String, String> {
        let Some(k) = self.on().ok().and_then(|d| d.privnet.held()) else { return BTreeMap::new() };
        k.facts(commonty_app_device::device::now()).people.iter().map(|p| (hex::encode(p.account), p.name.clone())).collect()
    }

    fn members(&self) -> BTreeMap<String, String> {
        let Some(k) = self.on().ok().and_then(|d| d.privnet.held()) else { return BTreeMap::new() };
        k.facts(commonty_app_device::device::now()).people.iter().filter(|p| !p.guest).map(|p| (hex::encode(p.account), p.name.clone())).collect()
    }

    fn invites(&self, thing: &str) -> Option<Value> {
        use commonty_network::kept::{Invites, Rec};
        let k = self.on().ok()?.privnet.held()?;
        k.all().iter().filter_map(|r| match Rec::decode(r) {
            Some(Rec::Invites { body, by, sig }) => {
                let list: Invites = serde_json::from_str(&body).ok()?;
                (list.thing == thing).then_some((list.version, json!({ "body": body, "by": by, "sig": sig })))
            }
            _ => None,
        }).max_by_key(|(v, _)| *v).map(|(_, r)| r)
    }

    fn change_invites(&self, name: &str, who: [u8; 32], stand: Stand) -> Result<(), String> {
        self.on()?.change_invites(name, &[(who, stand)])
    }

    fn poke(&self, address: &str, port: u16) -> Result<(), String> {
        let d = self.on()?;
        let (router, rt, _) = d.net.router().ok_or("not connected to the fleet")?;
        if let Some((stack, ip)) = d.privnet.reach(address) {
            commonty_app_device::net::off_runtime(|| rt.block_on(async move {
                if let Some((tx, mut rx)) = stack.open((ip, port).into()).await {
                    let _ = tokio::time::timeout(Duration::from_secs(2), rx.recv()).await;
                    drop(tx);
                }
            }));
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
        let k = self.on()?.ssh_key()?;
        Ok(commonty_app_device::ask_pace::openssh_public(&k.verifying_key().to_bytes()))
    }

    fn dropped(&self) -> Vec<std::path::PathBuf> {
        self.on().map(crate::games_mods::take_dropped).unwrap_or_default()
    }

    fn ask_first(&self, id: &str, paths: Vec<std::path::PathBuf>) {
        if let Ok(d) = self.on() {
            crate::games_mods::keep_asked(d, id, paths);
        }
    }

    fn asked(&self, id: &str) -> Vec<std::path::PathBuf> {
        self.on().map(|d| crate::games_mods::take_asked(d, id)).unwrap_or_default()
    }

    fn mods_get(&self, url: &str) -> Result<Vec<u8>, String> {
        self.on()?;
        commonty_games_mods::fetch(url).map_err(|e| match e {
            commonty_games_mods::Error::Network(_) => away::no_answer(e),
            e => e.to_string(),
        })
    }

    fn steam_item(&self, id: &str) -> Result<Vec<u8>, String> {
        self.on()?;
        commonty_games_mods::named::ask(id).map_err(|e| e.to_string())
    }

    fn mods_share(&self, zip_b64: &str) -> Result<Vec<u8>, String> {
        self.on()?;
        commonty_games_mods::thunderstore::share(zip_b64).map_err(|e| e.to_string())
    }

    fn kept(&self) -> Result<Option<Vec<u8>>, String> {
        let d = self.on()?;
        read_sealed(&d.dir, d.read_copy()?.device_key().as_ref())
    }

    fn keep(&self, bytes: &[u8]) {
        let Ok(d) = self.on() else { return };
        let Ok(c) = d.read_copy() else { return };
        if let Err(e) = keep_sealed(&d.dir, c.device_key().as_ref(), bytes) {
            eprintln!("games: the list not kept: {e}");
        }
    }

    fn here(&self) -> Option<u64> {
        self.sitting.as_ref()?.stands()
    }

    fn store_read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        if let Some(kept) = self.on()?.saves("games").kept(path)? {
            return Ok(kept);
        }
        self.on()?.with_client(|c| match c.get(path) {
            Ok(b) => Ok(Some(b)),
            Err(commonty_storage::Error::NotFound(_)) => Ok(None),
            Err(e) => Err(e.to_string()),
        })
    }

    fn store_write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.on()?.saves("games").write(path, bytes)
    }

    fn store_put(&self, path: &str, file: &std::path::Path) -> Result<String, String> {
        let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
        // the world itself: too large to keep, so a sync is waited out
        self.on()?.by("games").with_client_lent(|c| {
            let v = c.put_reader(path, std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())?;
            Ok(commonty_storage::client::show_version(&v))
        })
    }

    fn store_versions(&self, path: &str) -> Result<Vec<String>, String> {
        self.on()?.with_client(|c| match c.history(path) {
            Ok(h) => Ok(h.iter().filter(|e| !e.deleted).map(|e| commonty_storage::client::show_version(&e.version)).collect()),
            Err(commonty_storage::Error::NotFound(_)) => Ok(vec![]),
            Err(e) => Err(e.to_string()),
        })
    }

    fn store_history(&self, path: &str) -> Result<Vec<(String, u64, u64)>, String> {
        self.on()?.with_client(|c| match c.history(path) {
            Ok(h) => Ok(h.iter().filter(|e| !e.deleted).map(|e| (commonty_storage::client::show_version(&e.version), e.time, e.size)).collect()),
            Err(commonty_storage::Error::NotFound(_)) => Ok(vec![]),
            Err(e) => Err(e.to_string()),
        })
    }

    fn store_piece(&self, path: &str, version: &str, offset: u64, len: usize) -> Result<(Vec<u8>, u64), String> {
        use std::io::{Read, Seek};
        let v = commonty_storage::client::parse_version(version).ok_or("not a version")?;
        self.on()?.with_client(|c| {
            let mut r = c.reader_of(path, v).map_err(|e| e.to_string())?;
            let total = r.size();
            r.seek(std::io::SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
            let mut out = Vec::with_capacity(len.min(8 << 20));
            r.take(len as u64).read_to_end(&mut out).map_err(|e| e.to_string())?;
            Ok((out, total))
        })
    }

    fn store_list(&self, prefix: &str) -> Vec<String> {
        let Ok(d) = self.on() else { return vec![] };
        d.with_client(|c| Ok(c.list_under(prefix).into_iter().map(|l| l.name).collect())).unwrap_or_default()
    }

    fn scratch(&self) -> Result<PathBuf, String> {
        let d = self.on()?.dir.join("games-backups");
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        Ok(d)
    }

    fn now(&self) -> u64 {
        commonty_app_device::device::now()
    }

    fn later(&self, f: Box<dyn FnOnce() + Send>) {
        if let Ok(d) = self.on() {
            d.behind("games", move |_| f());
        }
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

    type Piece = Result<(Vec<u8>, u64), String>;

    // A source for one sitting: a lock ends it wherever a test says
    #[derive(Default)]
    struct Fake {
        // what the box says of its mods, and the mods sent to it
        mods: Mutex<Option<Result<Value, String>>>,
        sent: Mutex<Vec<Value>>,
        // each mod file's sha512; None: a server from before it says them
        sums: Mutex<Option<Value>>,
        // the lists of mods given to Thunderstore
        shared: Mutex<Vec<String>>,
        waits: Mutex<Option<(String, Vec<std::path::PathBuf>)>>,
        over: std::sync::atomic::AtomicBool,
        kept: Mutex<Option<Vec<u8>>>,
        // what the box says to a form, and the forms it was given
        says: Mutex<Option<Result<Value, String>>>,
        // settings this box does not know
        unknown: Mutex<Vec<String>>,
        given: Mutex<Vec<(u64, Value)>>,
        now: std::sync::atomic::AtomicU64,
        // a kept world's pieces, as storage answers them one after another
        pieces: Mutex<Vec<Piece>>,
        // locks in the middle of a call to the controller, or of the box's
        lock_at: Mutex<Option<(&'static str, &'static Games)>>,
        // what was asked of the box's game and of the controller, in order
        did: Mutex<Vec<String>>,
        invites_me: Mutex<Vec<Invited>>,
        // invitations not said yes to
        offered: Mutex<Vec<Invited>>,
        blocks: Mutex<Vec<[u8; 32]>>,
        refuses: std::sync::atomic::AtomicBool,
        silent: std::sync::atomic::AtomicBool,
        // this member manages sam's server, and what its box says of it
        manages: std::sync::atomic::AtomicBool,
        status: Mutex<Value>,
        poked: Mutex<Vec<String>>,
        players: Mutex<Option<Value>>,
        // what the box says when its game is to stop; none: as one that saved
        stops: Mutex<Option<Result<Value, String>>>,
        waited: Mutex<Vec<(String, Duration)>>,
        // done while the game is being stopped
        meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        // the invite list last signed, and whether this device holds it
        signed: Mutex<Vec<[u8; 32]>>,
        managing: Mutex<Vec<[u8; 32]>>,
        unheld: std::sync::atomic::AtomicBool,
        // names a gone server left people on, by the invite list or a guest's
        // grant, and the name the controller was last asked for
        listed: Mutex<Vec<String>>,
        granted: Mutex<Vec<String>>,
        // lists this device holds and cannot read
        garbled: Mutex<Vec<String>>,
        asked_name: Mutex<String>,
    }

    impl Fake {
        fn lock(&self, g: &Games) {
            self.over.store(true, std::sync::atomic::Ordering::SeqCst);
            g.forget(1);
        }
        fn at(&self, call: &str) {
            let l = *self.lock_at.lock().unwrap();
            if let Some((_, g)) = l.filter(|(c, _)| *c == call) {
                self.lock(g);
            }
        }
        fn kept_now(&self) -> Kept {
            serde_json::from_slice(self.kept.lock().unwrap().as_ref().unwrap()).unwrap()
        }
    }

    impl Source for Fake {
        fn ask_first(&self, id: &str, paths: Vec<std::path::PathBuf>) { *self.waits.lock().unwrap() = Some((id.into(), paths)); }
        fn asked(&self, id: &str) -> Vec<std::path::PathBuf> { self.waits.lock().unwrap().take_if(|w| w.0 == id).map(|w| w.1).unwrap_or_default() }
        fn me(&self) -> Result<(String, [u8; 32]), String> { Ok(("ann".into(), [1; 32])) }
        fn controller(&self, _: &str, p: &Value) -> Result<Value, String> {
            if let Some(n) = p["name"].as_str() {
                *self.asked_name.lock().unwrap() = n.into();
            }
            self.at("controller");
            self.did.lock().unwrap().push("controller".into());
            if self.refuses.load(std::sync::atomic::Ordering::SeqCst) {
                return Err("the controller refused".into());
            }
            Ok(json!({ "games": [{ "id": "00000000000000a1", "name": "craft", "game": "minecraft", "boxKey": hex::encode([2u8; 32]) }] }))
        }
        fn ask(&self, _: &[u8; 32], ask: &Value, wait: Duration) -> Result<Value, String> {
            self.at("ask");
            // what a box passes on, and nothing else
            assert!(commonty_storage_net::game::needs(ask).is_some(), "a box refuses {ask}");
            if let Some(what) = ask["req"]["do"].as_str() {
                self.waited.lock().unwrap().push((what.into(), wait));
                if what == "status" {
                    return if self.silent.load(std::sync::atomic::Ordering::SeqCst) { Err("its box did not answer".into()) } else { Ok(self.status.lock().unwrap().as_object().map_or(json!({}), |s| json!(s))) };
                }
                if let Some(p) = self.players.lock().unwrap().clone().filter(|_| what == "players") {
                    return Ok(p);
                }
                self.did.lock().unwrap().push(format!("game {what}"));
                if what == "mods" {
                    if let Some(m) = self.mods.lock().unwrap().clone() { return m; }
                }
                if let Some(sums) = self.sums.lock().unwrap().clone().filter(|_| what == "mod-sums") { return Ok(json!({ "sums": sums })); }
                if what == "mod-write" && ask["req"]["name"].as_str().is_some_and(|n| n.starts_with("laid")) && ask["req"]["over"] != true {
                    return Err(format!("mine {}", commonty_games_core::catalogue::NOT_OURS));
                }
                if ["mod-write", "mod-install", "mod-id"].contains(&what) { self.sent.lock().unwrap().push(ask["req"].clone()); }
                if what == "stop" {
                    let m = self.meanwhile.lock().unwrap().take();
                    if let Some(m) = m { m() }
                    return self.stops.lock().unwrap().clone().unwrap_or_else(|| Ok(json!({ "status": { "status": "stopped" } })));
                }
                return Ok(json!({}));
            }
            if ask["box"]["do"] == "configure" {
                if let Some(v) = self.unknown.lock().unwrap().iter().find(|v| ask["box"]["settings"]["settings"].get(v.as_str()).is_some()) {
                    return Err(format!("{v} cannot be set"));
                }
                self.given.lock().unwrap().push((ask["box"]["number"].as_u64().unwrap(), ask["box"]["settings"].clone()));
                return self.says.lock().unwrap().clone().unwrap();
            }
            Err("its box did not answer".into())
        }
        fn invited(&self) -> Vec<Invited> {
            if !self.manages.load(std::sync::atomic::Ordering::SeqCst) {
                return self.invites_me.lock().unwrap().clone();
            }
            vec![Invited { node: "craft.sam".into(), name: "craft".into(), owner: "sam".into(), owner_key: [3; 32], carrier: [2; 32], thing: commonty_accounts_guests::game_thing(&[3; 32], "craft"), place: Place::Manager }]
        }
        fn offers(&self) -> Vec<Invited> { self.offered.lock().unwrap().clone() }
        fn agree(&self, thing: &str) -> Result<(), String> {
            let mut o = self.offered.lock().unwrap();
            let at = o.iter().position(|i| i.thing == thing).ok_or("gone")?;
            self.invites_me.lock().unwrap().push(o.remove(at));
            Ok(())
        }
        fn blocked(&self) -> Vec<[u8; 32]> { self.blocks.lock().unwrap().clone() }
        fn names(&self) -> BTreeMap<String, String> { self.members() }
        fn members(&self) -> BTreeMap<String, String> { [1u8, 3, 4].iter().map(|n| (hex::encode([*n; 32]), format!("m{n}"))).collect() }
        fn players_of(&self, thing: &str) -> Vec<(String, String, bool)> {
            if self.granted.lock().unwrap().iter().any(|t| t == thing) {
                return vec![("9".into(), "gil".into(), true)];
            }
            self.signed.lock().unwrap().iter().map(|k| (hex::encode(k), "m".into(), false)).collect()
        }
        fn invites(&self, thing: &str) -> Option<Value> {
            if self.garbled.lock().unwrap().iter().any(|t| t == thing) {
                return Some(json!({ "body": "{\"thing\":" }));
            }
            if self.listed.lock().unwrap().iter().any(|t| t == thing) {
                return Some(json!({ "body": json!({ "thing": thing, "version": 1, "managers": [], "invited": [hex::encode([3u8; 32])] }).to_string() }));
            }
            let signed = self.signed.lock().unwrap();
            if signed.is_empty() || self.unheld.load(std::sync::atomic::Ordering::SeqCst) {
                return None;
            }
            let managers = self.managing.lock().unwrap().iter().map(hex::encode).collect::<Vec<_>>();
            Some(json!({ "body": json!({ "thing": thing, "version": 1, "managers": managers, "invited": signed.iter().map(hex::encode).collect::<Vec<_>>() }).to_string() }))
        }
        fn change_invites(&self, _: &str, who: [u8; 32], stand: Stand) -> Result<(), String> {
            for (list, on) in [(&self.signed, Stand::Invited), (&self.managing, Stand::Manager)] {
                let mut l = list.lock().unwrap();
                l.retain(|k| *k != who);
                l.extend((stand == on).then_some(who));
            }
            Ok(())
        }
        fn poke(&self, address: &str, _: u16) -> Result<(), String> { self.poked.lock().unwrap().push(address.into()); Ok(()) }
        fn ssh_key(&self) -> Result<String, String> { Ok("ssh-ed25519 AAAA".into()) }
        fn steam_item(&self, id: &str) -> Result<Vec<u8>, String> {
            let app = match id { "222" => 108600, "444" => 4000, _ => return Err("away".into()) };
            Ok(json!({ "response": { "publishedfiledetails": [{ "result": 1, "consumer_app_id": app, "title": "Tools", "description": "Mod ID: Alpha\nMod ID: Beta" }] } }).to_string().into_bytes())
        }
        fn mods_share(&self, zip: &str) -> Result<Vec<u8>, String> {
            self.shared.lock().unwrap().push(zip.into());
            Ok(br#"{"key":"0190a1b2-0000"}"#.to_vec())
        }
        fn mods_get(&self, url: &str) -> Result<Vec<u8>, String> {
            if url == "https://thunderstore.io/api/experimental/package/denikson/BepInExPack_Valheim/" {
                return Ok(json!({ "namespace": "denikson", "name": "BepInExPack_Valheim", "full_name": "denikson-BepInExPack_Valheim", "latest": {
                    "version_number": "5.4.2202", "download_url": "https://thunderstore.io/package/download/denikson/BepInExPack_Valheim/5.4.2202/", "dependencies": [] } }).to_string().into_bytes());
            }
            // Thunderstore's Big 1.10.0, which requires Lib 2.0.0
            if let Some(name) = url.strip_prefix("https://thunderstore.io/api/experimental/package/A/") {
                let (name, version, needs) = match name { "Big/" => ("Big", "1.10.0", json!(["A-Lib-1.0.0"])), "Lib/" => ("Lib", "2.0.0", json!([])), _ => return Err(commonty_games_mods::Error::NotThere.to_string()) };
                return Ok(json!({ "namespace": "A", "name": name, "full_name": format!("A-{name}"), "latest": {
                    "version_number": version, "download_url": format!("https://thunderstore.io/package/download/A/{name}/{version}/"), "dependencies": needs } }).to_string().into_bytes());
            }
            if url.starts_with("https://thunderstore.io/package/download/A/") { return Ok(b"PK".to_vec()); }
            // Vintage Story's: Big requires Lib, and Lib requires Big
            if let Some(p) = url.strip_prefix("https://mods.vintagestory.at/api/mod/") {
                let (id, name, versions) = match p { "7" | "big" => (7, "Big", ["2.0.0", "1.0.0"]), "lib" => (8, "Lib", ["1.1.0", "1.0.0"]), _ => return Ok(br#"{"statuscode":"404"}"#.to_vec()) };
                let r = versions.map(|v| json!({ "mainfile": format!("https://mods.vintagestory.at/download/{id}/{name}_{v}.zip"), "filename": format!("{name}_{v}.zip"), "modversion": v, "tags": ["1.20.4"] }));
                return Ok(json!({ "statuscode": "200", "mod": { "modid": id, "name": name, "releases": r } }).to_string().into_bytes());
            }
            if let Some(f) = url.strip_prefix("https://mods.vintagestory.at/download/") {
                let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
                z.start_file("modinfo.json", zip::write::SimpleFileOptions::default()).unwrap();
                std::io::Write::write_all(&mut z, if f.starts_with('7') { br#"{"dependencies":{"game":"1.20.0","Lib":"1.0.0"}}"# } else { br#"{"dependencies":{"big":""}}"# }).unwrap();
                return Ok(z.finish().unwrap().into_inner());
            }
            // Modrinth's map: three versions, the newest a beta; its older one's file is known by its hash
            match url.strip_prefix("https://api.modrinth.com/v2/") {
                Some("version_file/aa?algorithm=sha512") => return Ok(json!({ "project_id": "map", "id": "v1" }).to_string().into_bytes()),
                Some("version_file/bb?algorithm=sha512") => return Ok(json!({ "project_id": "map", "id": "v3" }).to_string().into_bytes()),
                Some(w) if w.starts_with("version_file/") => return Err(commonty_games_mods::Error::NotThere.to_string()),
                Some(w) if w.starts_with("project/map/version?") => {
                    let v = |id: &str, kind: &str| json!({ "id": id, "name": "Map", "version_number": id, "version_type": kind, "loaders": ["fabric"], "game_versions": ["1.21.1"], "dependencies": [],
                        "files": [{ "primary": true, "url": format!("https://cdn.modrinth.com/data/map-{id}.jar"), "hashes": {} }] });
                    return Ok(json!([v("v3", "beta"), v("v2", "release"), v("v1", "release")]).to_string().into_bytes());
                }
                _ => {}
            }
            // two of ficsit.app's mods, SML larger than one piece
            let file = |r: &str| if r == "SML" { vec![7u8; 5 << 20] } else { b"smart".to_vec() };
            if let Some(r) = url.strip_prefix("https://api.ficsit.app/v1/version/") {
                return Ok(file(r.split('/').next().unwrap()));
            }
            // a NeoForge modpack of two versions, and a mod for every loader and game version
            if let Some(what) = url.strip_prefix("https://api.modrinth.com/v2/") {
                let v = |l: &str, g: &str| json!({ "name": "Extra", "version_number": "1", "loaders": [l, "x"], "game_versions": [g], "dependencies": [],
                    "files": [{ "primary": true, "url": format!("https://cdn.modrinth.com/data/{l}-{g}.jar"), "hashes": {} }] });
                return Ok(match what {
                    "project/pack" => json!({ "versions": ["old", "new"] }),
                    "version/old" => v("fabric", "1.20.1"),
                    "version/new" => v("neoforge", "1.21.1"),
                    w if w.starts_with("project/extra/version?") => json!([v("fabric", "1.20.1"), v("neoforge", "1.21.1"), v("fabric", "1.21.1")]),
                    w if w.starts_with("search?") && w.contains("neoforge") && w.contains("1.21.1") => json!({ "hits": [{ "project_id": "extra", "title": "Extra" }] }),
                    _ => return Err(format!("none: {what}")),
                }.to_string().into_bytes());
            }
            if url.starts_with("https://cdn.modrinth.com/data/") { return Ok(b"PK".to_vec()); }
            if !url.starts_with("https://api.ficsit.app/v2/query?") { return Err("none".into()); }
            let one = |r: &str, version: &str, needs: Value| json!({ "mod_reference": r, "name": r, "versions": [{ "version": version, "game_version": ">=520140", "stability": "release", "dependencies": needs,
                "targets": [{ "targetName": "LinuxServer", "link": format!("/v1/version/{r}/LinuxServer/download"), "size": 9, "hash": commonty_games_mods::sha256(&file(r)) }] }] });
            let needs = json!([{ "mod_reference": "SML", "condition": "^3.12.1", "optional": false }]);
            Ok(json!({ "data": { "getMods": { "mods": [one("SML", "3.12.1", json!([])), one("Smart", "1.0.0", needs)] } } }).to_string().into_bytes())
        }
        fn kept(&self) -> Result<Option<Vec<u8>>, String> { Ok(self.kept.lock().unwrap().clone()) }
        fn keep(&self, bytes: &[u8]) { *self.kept.lock().unwrap() = Some(bytes.to_vec()); }
        fn here(&self) -> Option<u64> { (!self.over.load(std::sync::atomic::Ordering::SeqCst)).then_some(1) }
        fn store_read(&self, _: &str) -> Result<Option<Vec<u8>>, String> { Ok(None) }
        fn store_write(&self, _: &str, _: &[u8]) -> Result<(), String> { Ok(()) }
        fn store_put(&self, _: &str, _: &std::path::Path) -> Result<String, String> { Err("none".into()) }
        fn store_versions(&self, _: &str) -> Result<Vec<String>, String> { Ok(vec![]) }
        fn store_history(&self, _: &str) -> Result<Vec<(String, u64, u64)>, String> { Ok(vec![]) }
        fn store_piece(&self, _: &str, _: &str, _: u64, _: usize) -> Result<(Vec<u8>, u64), String> {
            let mut p = self.pieces.lock().unwrap();
            if p.is_empty() { Err("none".into()) } else { p.remove(0) }
        }
        fn store_list(&self, _: &str) -> Vec<String> { vec![] }
        fn scratch(&self) -> Result<PathBuf, String> { Err("none".into()) }
        fn now(&self) -> u64 { self.now.load(std::sync::atomic::Ordering::SeqCst) }
        fn later(&self, f: Box<dyn FnOnce() + Send>) { f() }
        fn sleep(&self, d: Duration) { self.now.fetch_add(d.as_secs(), std::sync::atomic::Ordering::SeqCst); }
    }

    // a server that is on and whose system never answers is never said to run
    #[test]
    fn a_server_that_did_not_come_up_says_so_until_it_does() {
        let c = json!({ "running": true, "pending": null });
        let word = |h: &Heard, joining| state(Some(&c), Some(h), joining)["label"].as_str().unwrap().to_string();
        let silent = |secs: u64| Heard { at: 9, status: json!({ "vm": true, "spec": false, "status": null, "want_running": true, "silent": secs }), ..Heard::default() };
        assert_eq!(word(&silent(20), false), "starting");
        assert_eq!(word(&silent(COMES_UP_IN), false), "did not come up");
        assert_eq!(guests_state(Some(&silent(500).status))["state"], "silent", "a guest reads the same");
        let up = Heard { status: json!({ "vm": true, "spec": true, "status": { "status": "running" }, "want_running": true }), came_up: true, ..Heard::default() };
        assert_eq!(word(&up.clone().after(silent(500), true), false), "running", "late, and up all the same");
        // a box from before `silent`: counted from when it first said so
        let old = |at| Heard { at, error: Some(format!("{NOT_ANSWERING}: x")), ..Heard::default() };
        let h = old(100).after(Heard::default(), true);
        assert_eq!((word(&h, false).as_str(), h.silent()), ("starting", Some(0)));
        let h = old(100 + COMES_UP_IN).after(h, true);
        assert_eq!(word(&h, false), "did not come up");
        // one that was up is not one that never came up
        let h = old(100).after(up.clone(), true);
        assert_eq!((h.silent(), word(&h, false).as_str()), (None, "running"));
        // its box out of reach: nothing is claimed of one never heard
        let away = Heard { error: Some("its box did not answer".into()), ..Heard::default() };
        assert_eq!(word(&away.clone().after(Heard::default(), true), false), "not heard from");
        assert_eq!(word(&away.after(up, true), false), "running");
    }

    // the person picked a file that is there: it stays whole until the new
    // one is, and nothing half written is left beside it
    /// The accounts on `thing`'s invite list, members and managers
    fn listed(src: &dyn Source, thing: &str) -> Vec<String> {
        src.invites(thing)
            .and_then(|r| serde_json::from_str::<commonty_network::kept::Invites>(r["body"].as_str()?).ok())
            .map(|l| l.invited.into_iter().chain(l.managers).collect())
            .unwrap_or_default()
    }

    #[test]
    fn a_refused_server_names_the_game() {
        let no = |e: &str, id: &str| refused(e.into(), catalogue().game(id).unwrap(), false, &Value::Null);
        assert_eq!(no("refused no-box: this server needs 12 GB", "satisfactory"), "Satisfactory needs 12 GB");
        assert_eq!(no("refused not-made: a server by that name", "terraria"), "a server by that name");
        // whatever the list shows: it is not for want of room
        let room = json!({ "room": { "any": { "cpuMillis": 4000, "memory": 8u64 << 30, "box": "home1" } } });
        for (mine, whose) in [(false, "The"), (true, "Your")] {
            assert_eq!(refused(format!("409: no-box: {NO_IMAGE_YET}"), catalogue().game("satisfactory").unwrap(), mine, &room), format!("{whose} boxes are still getting ready for games. Satisfactory can be started once one is."));
        }
        assert_eq!(no("could not reach the controller", "terraria"), "could not reach the controller");
    }

    // three boxes of one's own that offer a quarter of themselves, nothing on
    // any: the words and the room are the 0.48 controller's own answer to them
    // (32 GB and 16 cores, 16 and 8, 12 and 4)
    #[test]
    fn boxes_that_offer_less_than_they_have_are_said_as_they_are() {
        let g = catalogue().game("satisfactory").unwrap();
        let list = json!({
            "room": { "any": { "cpuMillis": 4000, "memory": 8_321_499_136u64, "box": "home1" }, "mine": { "cpuMillis": 2250, "memory": 5_153_751_040u64, "box": "home1" } },
            "elsewhere": { "running": 0, "most": 1, "free": { "cpuMillis": 2000, "memory": 4u64 << 30 } },
        });
        let full = "refused no-box: no box that may run it has room for it now";
        assert_eq!(refused(full.into(), g, false, &list), "Satisfactory needs 12 GB of memory and 4 cores. The most one box offers you now is 7.7 GB of memory and 4 cores (home1).");
        assert_eq!(refused(full.into(), g, true, &list), "Satisfactory needs 12 GB of memory and 4 cores. The most one of your boxes offers My hardware only now is 4.7 GB of memory and 2.25 cores (home1).");
    }

    // whatever a controller up to 0.48 answers and lists: no advice that may
    // not help, and nothing of My hardware only to one who chose Any box
    #[test]
    fn a_refusal_advises_only_what_the_list_shows_would_help() {
        let g = catalogue().game("satisfactory").unwrap();
        let room = |gib: u64| if gib == 0 { Value::Null } else { json!({ "cpuMillis": 4000, "memory": gib << 30, "box": "attic" }) };
        let one = format!("1 game server{ONE_ELSEWHERE}");
        for words in UP_TO_048.into_iter().chain([one.as_str()]) {
            for (any, own, running) in [0, 8, 16].into_iter().flat_map(|a| [0, 8].into_iter().flat_map(move |o| [0, 1].map(|n| (a, o, n)))) {
                let list = json!({ "room": { "any": room(any), "mine": room(own) }, "elsewhere": { "running": running, "most": 1, "free": { "cpuMillis": 2000, "memory": 4u64 << 30 } } });
                for mine in [false, true] {
                    let s = refused(format!("refused no-box: {words}"), g, mine, &list);
                    assert!(s.starts_with("Satisfactory needs 12 GB of memory and 4 cores."), "{s}");
                    assert!(!s.to_lowercase().contains("make room") && !s.contains("add a box") && !s.contains("chipped") && !s.contains("fleet share"), "{s}");
                    assert!(mine || !s.contains("My hardware only"), "{s}");
                    // what it needs is not said alone, as if no box had it
                    assert_ne!(s, "Satisfactory needs 12 GB of memory and 4 cores.");
                    assert_eq!(s.contains("Stop one"), !mine && any == 16 && (running == 1 || words == one), "{s}");
                    assert_eq!(s.contains("Any box has room"), mine && any == 16 && running == 0, "{s}");
                }
            }
            // a list that could not be read claims no number
            assert!(!refused(format!("refused no-box: {words}"), g, false, &Value::Null).contains("The most"));
        }
    }

    #[test]
    fn a_refused_change_is_said_in_words_of_the_app() {
        let one = format!("1 game server{ONE_ELSEWHERE}");
        for words in [one.as_str(), PAST_ALLOWANCE, PAST_PIN, ITS_BOX_FULL] {
            assert_ne!(said(format!("refused not-changed: {words}")), words);
        }
        assert!(said(format!("refused not-changed: {one}")).ends_with("Stop one first."));
    }

    // the box's word as it comes (commonty-games-box), not a made-up shape
    #[test]
    fn a_guest_sees_the_state_a_member_does() {
        let says = |v: Value| guests_state(Some(&v))["state"].as_str().unwrap().to_string();
        assert_eq!(says(json!({ "vm": true, "spec": true, "status": { "status": "running" }, "want_running": true, "asleep": false })), "running");
        assert_eq!(says(json!({ "vm": true, "spec": true, "status": { "status": "starting" }, "want_running": true, "asleep": false })), "starting");
        assert_eq!(says(json!({ "vm": false, "spec": false, "status": null, "want_running": false, "asleep": false })), "stopped");
        assert_eq!(says(json!({ "vm": false, "spec": false, "status": null, "want_running": true, "asleep": true })), "asleep");
        assert_eq!(guests_state(None)["state"], "unknown");
    }

    // a modpack's server has the pack's own loader and Minecraft version
    #[test]
    fn a_mod_for_a_modpack_fits_the_pack() {
        let (g, f, src) = fake(1);
        let id = "00000000000000a1";
        g.list_heard(&*src, Ok(json!({ "games": [{ "id": id, "name": "pack", "game": "minecraft-modpack", "boxKey": hex::encode([2u8; 32]) }] })));
        *f.mods.lock().unwrap() = Some(Ok(json!({ "mods": [], "pieces": true })));
        let form = |project: &str, version: &str| g.at(&*src, |st| {
            st.heard.insert(id.into(), Heard { settings: json!({ "settings": { "PROJECT_ID": project, "VERSION_ID": version } }), ..Heard::default() });
        }).unwrap();
        for (version, file) in [("latest", "neoforge-1.21.1.jar"), ("", "neoforge-1.21.1.jar"), ("old", "fabric-1.20.1.jar")] {
            form("pack", version);
            assert_eq!(g.mod_install(&*src, id, "extra").unwrap()["installed"], json!([file]), "{version}");
        }
        form("pack", "latest");
        assert_eq!(g.mod_search(&*src, id, "ex").unwrap()[0]["project"], "extra");
        form("", "latest");
        assert_eq!(g.mod_install(&*src, id, "extra").unwrap_err(), "set the server's modpack in Settings first");
        form("zip", "latest");
        assert!(g.mod_install(&*src, id, "extra").unwrap_err().contains("drop a mod's file here"));
    }

    // the schedule shows where the box knows of one, to those who may set it,
    // and stays while the box says nothing; players hear what is planned
    #[test]
    fn a_schedule_only_where_the_box_carries_it_out() {
        let k = |place| Known { id: "a.sam".into(), name: "a".into(), game: "minecraft".into(), owner: Some("sam".into()), node: "a.sam".into(), carrier: None, place, thing: "game:x:a".into(), entry: None };
        let see = |place, h: &Heard| page(&k(place), h, false, &Value::Null, &BTreeMap::new(), &[]);
        let up = json!({ "vm": true, "status": { "status": "running" }, "want_running": true });
        let old = Heard { status: up.clone(), ..Heard::default() };
        assert_eq!(see(Place::Manager, &old)["can"]["schedule"], false);
        let mut status = up;
        status["planned"] = json!({ "next": { "kind": "restart", "at": 5 }, "off": null });
        let new = Heard { status, plan: json!({ "restarts": [] }), ..Heard::default() };
        assert_eq!(see(Place::Manager, &new)["can"]["schedule"], true);
        assert_eq!((&see(Place::Player, &new)["can"]["schedule"], &see(Place::Player, &new)["planned"]["next"]["at"]), (&json!(false), &json!(5)));
        let silent = Heard { error: Some("its box did not answer".into()), ..Heard::default() }.after(new, true);
        assert_eq!(see(Place::Manager, &silent)["can"]["schedule"], true);
        // off for its downtime: said so, and not joined
        let down = Heard { status: json!({ "vm": false, "asleep": true, "want_running": true, "planned": { "off": { "until": 9 } } }), ..Heard::default() };
        assert_eq!(state(None, Some(&down), false)["state"], "down");
        assert_eq!(guests_state(Some(&down.status))["state"], "down");
    }

    // the players' code holds the loader and the mods that are on, at their
    // versions; a file from elsewhere is named instead
    #[test]
    fn a_pack_code_holds_the_mods_that_are_on() {
        let (g, f, src) = fake(1);
        let id = "00000000000000a1";
        g.list_heard(&*src, Ok(json!({ "games": [{ "id": id, "name": "midgard", "game": "valheim-bepinex", "boxKey": hex::encode([2u8; 32]) }] })));
        let on = |mods: Value| *f.mods.lock().unwrap() = Some(Ok(json!({ "mods": mods, "pieces": true })));
        on(json!([{ "name": "A-Big-1.2.3", "on": true }, { "name": "A-Off-1.0.0", "on": false }, { "name": "Own.dll", "on": true }]));
        assert_eq!(g.mod_code(&*src, id).unwrap(), json!({ "code": "0190a1b2-0000", "byHand": ["Own.dll"] }));
        let zip = base64::engine::general_purpose::STANDARD.decode(f.shared.lock().unwrap().pop().unwrap()).unwrap();
        let mut said = String::new();
        std::io::Read::read_to_string(&mut zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap().by_name("export.r2x").unwrap(), &mut said).unwrap();
        let names: Vec<&str> = said.lines().filter_map(|l| l.strip_prefix("  - name: ")).collect();
        assert_eq!(names, ["denikson-BepInExPack_Valheim", "A-Big"]);
        assert!(said.contains("major: 5\n      minor: 4\n      patch: 2202\n"));
        // nothing of Thunderstore's on: nothing is given to it
        on(json!([{ "name": "Own.dll", "on": true }]));
        assert!(g.mod_code(&*src, id).unwrap_err().contains("no code"));
        assert!(f.shared.lock().unwrap().is_empty());
    }

    #[test]
    fn a_satisfactory_mod_goes_with_what_it_needs() {
        let (g, f, src) = fake(1);
        g.list_heard(&*src, Ok(json!({ "games": [{ "id": "00000000000000a1", "name": "plant", "game": "satisfactory", "boxKey": hex::encode([2u8; 32]) }] })));
        let add = |says: Result<Value, String>| {
            *f.mods.lock().unwrap() = Some(says);
            f.sent.lock().unwrap().clear();
            let r = g.mod_install(&*src, "00000000000000a1", "Smart");
            (r, f.sent.lock().unwrap().clone())
        };
        let (r, sent) = add(Ok(json!({ "mods": [], "build": "520140", "pieces": true })));
        assert_eq!(r.unwrap()["installed"], json!(["SML.zip", "Smart.zip"]));
        // SML first, in two pieces with the whole's hash, taking an older one's place
        let of = |s: &Value| (s["name"].as_str().unwrap().to_string(), s["offset"].as_u64().unwrap(), s["end"] == true, s["replace"] == true);
        assert_eq!(sent.iter().map(of).collect::<Vec<_>>(), [("SML.zip".into(), 0, false, true), ("SML.zip".into(), 4 << 20, true, true), ("Smart.zip".into(), 0, true, true)]);
        assert_eq!(sent[1]["sha256"], commonty_games_mods::sha256(&vec![7u8; 5 << 20]));
        // SML is there: only the mod goes
        let (_, sent) = add(Ok(json!({ "mods": [{ "name": "SML", "on": true, "version": "3.12.1" }], "build": "520140", "pieces": true })));
        assert_eq!(sent.len(), 1);
        // nothing goes to a server of another game version, one that has not said its own, or an older box
        for (says, why) in [
            (Ok(json!({ "mods": [], "build": "500000", "pieces": true })), "Smart has no version for a server of this game version"),
            (Ok(json!({ "mods": [], "build": null, "pieces": true })), "nothing on it changed"),
            (Err("this game takes no mods".to_string()), "its Mods tab says how"),
        ] {
            let (r, sent) = add(says);
            let e = r.unwrap_err();
            assert!(e.contains(why) && sent.is_empty(), "{e}");
        }
    }

    // a newer version is named, and goes in the old one's place with what it
    // requires; what is there and no older stays, and stops nothing
    #[test]
    fn a_mod_is_updated_in_the_old_ones_place() {
        let (g, f, src) = fake(1);
        let id = "00000000000000a1";
        g.list_heard(&*src, Ok(json!({ "games": [{ "id": id, "name": "midgard", "game": "valheim-bepinex", "boxKey": hex::encode([2u8; 32]) }] })));
        let on = |names: &[(&str, bool)], sums: bool| {
            *f.mods.lock().unwrap() = Some(Ok(json!({ "mods": names.iter().map(|(n, on)| json!({ "name": n, "on": on })).collect::<Vec<_>>(), "pieces": true, "updates": sums })));
            f.sent.lock().unwrap().clear();
            f.did.lock().unwrap().clear();
        };
        let sent = || f.sent.lock().unwrap().iter().map(|s| (s["name"].as_str().unwrap().to_string(), s["replace"] == true, s["instead"].clone())).collect::<Vec<_>>();
        // 1.9 is older than 1.10; one of its own, and one Thunderstore has no more, are left alone
        on(&[("A-Big-1.9.0", true), ("A-Lib-2.0.0", true), ("Own.dll", true), ("A-Gone-1.0.0", true)], true);
        assert_eq!(g.mods_newer(&*src, id).unwrap(), json!({ "newer": [{ "name": "A-Big-1.9.0", "project": "A/Big", "version": "1.10.0" }] }));
        assert_eq!(g.mod_install(&*src, id, "A/Big").unwrap(), json!({ "restart": true, "installed": [], "updated": ["A-Big-1.10.0.zip"] }));
        assert_eq!(sent(), [("A-Big-1.10.0.zip".into(), true, json!(["A-Big-1.9.0"]))]);
        // an older one it requires goes along, first; two versions side by side are one again
        on(&[("A-Big-1.9.0", true), ("A-Big-1.10.0", true), ("A-Lib-1.0.0", true)], true);
        assert_eq!(g.mods_newer(&*src, id).unwrap()["newer"].as_array().unwrap().iter().map(|n| n["name"].as_str().unwrap()).collect::<Vec<_>>(), ["A-Big-1.9.0", "A-Lib-1.0.0"]);
        g.mod_install(&*src, id, "A/Big").unwrap();
        assert_eq!(sent(), [("A-Lib-2.0.0.zip".into(), true, json!(["A-Lib-1.0.0"])), ("A-Big-1.10.0.zip".into(), true, json!(["A-Big-1.9.0"]))]);
        // a new one whose required mod is there already
        on(&[("A-Lib-2.0.0", true)], true);
        assert_eq!(g.mod_install(&*src, id, "A/Big").unwrap()["installed"], json!(["A-Big-1.10.0.zip"]));
        assert_eq!(sent(), [("A-Big-1.10.0.zip".into(), false, Value::Null)]);
        // the newest is there, or a newer one than Thunderstore's: nothing goes
        for there in ["A-Big-1.10.0", "A-Big-2.0.0"] {
            on(&[(there, true), ("A-Lib-2.0.0", true)], true);
            assert_eq!(g.mods_newer(&*src, id).unwrap(), json!({ "newer": [] }));
            assert!(g.mod_install(&*src, id, "A/Big").unwrap_err().contains("no newer version") && sent().is_empty());
        }
        // a server from before: the new one is in before the old one goes, and off as that was
        on(&[("A-Big-1.9.0", false), ("A-Lib-2.0.0", true)], false);
        g.mod_install(&*src, id, "A/Big").unwrap();
        assert_eq!(sent(), [("A-Big-1.10.0.zip".into(), true, Value::Null)]);
        let did: Vec<String> = f.did.lock().unwrap().iter().filter(|d| d.starts_with("game mod-") && *d != "game mod-sums").cloned().collect();
        assert_eq!(did, ["game mod-write", "game mod-switch", "game mod-remove"]);
    }

    // from Vintage Story's own site: what a mod requires, by its own word,
    // goes first, and an older file of it gives its place
    #[test]
    fn a_vintage_story_mod_comes_with_what_it_requires() {
        let (g, f, src) = fake(1);
        let id = "00000000000000a1";
        g.list_heard(&*src, Ok(json!({ "games": [{ "id": id, "name": "hearth", "game": "vintage-story", "boxKey": hex::encode([2u8; 32]) }] })));
        let runs = |v: &str| g.at(&*src, |st| { st.heard.insert(id.into(), Heard { settings: json!({ "settings": { "RELEASE_VERSION": v } }), ..Heard::default() }); }).unwrap();
        let on = |names: &[&str], files: bool| {
            *f.mods.lock().unwrap() = Some(Ok(json!({ "mods": names.iter().map(|n| json!({ "name": n, "on": true })).collect::<Vec<_>>(), "pieces": true, "updates": true, "files": files })));
            f.sent.lock().unwrap().clear();
        };
        let sent = || f.sent.lock().unwrap().iter().map(|s| (s["name"].as_str().unwrap().to_string(), s["instead"].clone())).collect::<Vec<_>>();
        runs("latest");
        on(&["Own.dll"], true);
        assert_eq!(g.mod_install(&*src, id, "7").unwrap()["installed"], json!(["Lib_1.1.0.zip", "Big_2.0.0.zip"]));
        assert_eq!(sent(), [("Lib_1.1.0.zip".into(), Value::Null), ("Big_2.0.0.zip".into(), Value::Null)]);
        on(&["Big_1.0.0.zip", "Lib_1.1.0.zip"], true);
        assert_eq!(g.mod_install(&*src, id, "7").unwrap()["updated"], json!(["Big_2.0.0.zip"]));
        assert_eq!(sent(), [("Big_2.0.0.zip".into(), json!(["Big_1.0.0.zip"]))]);
        on(&["Big_2.0.0.zip", "Lib_1.1.0.zip"], true);
        assert!(g.mod_install(&*src, id, "7").unwrap_err().contains("no newer version") && sent().is_empty());
        // none for the server's game version, and a server from before
        runs("1.18.0");
        on(&[], true);
        assert!(g.mod_install(&*src, id, "7").unwrap_err().contains("no version for a server of this game version") && sent().is_empty());
        on(&[], false);
        assert!(g.mod_install(&*src, id, "7").unwrap_err().contains("made before mods") && sent().is_empty());
    }

    #[test]
    fn a_minecraft_mods_version_is_known_by_its_file() {
        let (g, f, src) = fake(1);
        let id = "00000000000000a1";
        g.list_heard(&*src, Ok(json!({ "games": [{ "id": id, "name": "craft", "game": "minecraft-fabric", "boxKey": hex::encode([2u8; 32]) }] })));
        g.at(&*src, |st| { st.heard.insert(id.into(), Heard { settings: json!({ "settings": { "MC_VERSION": "1.21.1" } }), ..Heard::default() }); }).unwrap();
        let on = |sum: Option<&str>| {
            *f.mods.lock().unwrap() = Some(Ok(json!({ "mods": [{ "name": "renamed.jar", "on": true }, { "name": "own.jar", "on": true }], "pieces": true, "updates": sum.is_some() })));
            *f.sums.lock().unwrap() = sum.map(|s| json!({ "renamed.jar": s, "own.jar": "cc" }));
            f.sent.lock().unwrap().clear();
        };
        // the newest release, not the beta
        on(Some("aa"));
        assert_eq!(g.mods_newer(&*src, id).unwrap(), json!({ "newer": [{ "name": "renamed.jar", "project": "map", "version": "v2" }] }));
        g.mod_install(&*src, id, "map").unwrap();
        let sent = f.sent.lock().unwrap().clone();
        assert_eq!((sent.len(), &sent[0]["name"], &sent[0]["instead"]), (1, &json!("map-v2.jar"), &json!(["renamed.jar"])));
        // whoever has the beta is not taken back to the release
        on(Some("bb"));
        assert_eq!(g.mods_newer(&*src, id).unwrap(), json!({ "newer": [] }));
        assert!(g.mod_install(&*src, id, "map").is_err() && f.sent.lock().unwrap().is_empty());
        // a server that can't say them: none is offered
        on(None);
        assert_eq!(g.mods_newer(&*src, id).unwrap(), json!({ "newer": [] }));
    }

    #[test]
    fn a_satisfactory_mod_has_a_newer_version() {
        let (g, f, src) = fake(1);
        let id = "00000000000000a1";
        g.list_heard(&*src, Ok(json!({ "games": [{ "id": id, "name": "plant", "game": "satisfactory", "boxKey": hex::encode([2u8; 32]) }] })));
        let at = |version: &str, build: Value| {
            *f.mods.lock().unwrap() = Some(Ok(json!({ "mods": [{ "name": "SML", "on": true, "version": version }], "build": build, "pieces": true })));
            g.mods_newer(&*src, id).unwrap()["newer"].clone()
        };
        assert_eq!(at("3.12.0", json!("520140")), json!([{ "name": "SML", "project": "SML", "version": "3.12.1" }]));
        assert_eq!((at("3.12.1", json!("520140")), at("3.12.0", Value::Null)), (json!([]), json!([])));
    }

    #[test]
    fn a_mod_laid_by_hand_is_replaced_only_after_a_yes() {
        let (g, f, src) = fake(1);
        g.list_heard(&*src, Ok(json!({ "games": [{ "id": "00000000000000a1", "name": "bed", "game": "minecraft-bedrock", "boxKey": hex::encode([2u8; 32]) }] })));
        *f.mods.lock().unwrap() = Some(Ok(json!({ "mods": [], "pieces": true, "files": true })));
        let tmp = tempfile::tempdir().unwrap();
        let paths: Vec<_> = ["a.mcpack", "laid.mcpack", "b.mcpack"].iter().map(|n| tmp.path().join(n)).collect();
        for p in &paths { std::fs::write(p, "x").unwrap(); }
        let sent = || std::mem::take(&mut *f.sent.lock().unwrap()).iter().map(|r| (r["name"].as_str().unwrap().to_string(), r["over"] == true)).collect::<Vec<_>>();
        let r = g.mods_put(&*src, "00000000000000a1", &paths, false).unwrap();
        assert_eq!((&r["ask"], &r["restart"]), (&json!("mine"), &json!(true)));
        assert_eq!(sent(), [("a.mcpack".to_string(), false)]);
        // another server's yes is not this one's
        assert!(src.asked("00000000000000b2").is_empty());
        let r = g.mods_put(&*src, "00000000000000a1", &src.asked("00000000000000a1"), true).unwrap();
        assert!(r["ask"].is_null());
        assert_eq!(sent(), [("laid.mcpack".to_string(), true), ("b.mcpack".to_string(), false)]);
        // the yes came too late, or twice
        assert!(g.mods_put(&*src, "00000000000000a1", &src.asked("00000000000000a1"), true).unwrap_err().contains("again"));
    }

    #[test]
    fn a_mod_by_file_waits_for_a_box_that_knows_how_it_lies() {
        let (g, f, src) = fake(1);
        g.list_heard(&*src, Ok(json!({ "games": [{ "id": "00000000000000a1", "name": "days", "game": "7-days-to-die", "boxKey": hex::encode([2u8; 32]) }] })));
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("Better")).unwrap();
        std::fs::write(tmp.path().join("Better/ModInfo.xml"), "x").unwrap();
        let put = |on: Value, name: &str| {
            *f.mods.lock().unwrap() = Some(Ok(on));
            f.sent.lock().unwrap().clear();
            let r = g.mods_put(&*src, "00000000000000a1", &[tmp.path().join("Better"), tmp.path().join(name)], false);
            (r, f.sent.lock().unwrap().len())
        };
        let new = json!({ "mods": [], "build": null, "pieces": true, "files": true });
        std::fs::write(tmp.path().join("a.zip"), "PK").unwrap();
        assert_eq!(put(new.clone(), "a.zip").1, 2);
        // one that can't be read stops all before any goes
        let (r, sent) = put(new, "gone.zip");
        assert!(r.is_err() && sent == 0);
        let (r, sent) = put(json!({ "mods": [], "pieces": true }), "a.zip");
        assert!(r.unwrap_err().contains("its Mods tab says how") && sent == 0);
    }

    #[test]
    fn a_mod_by_id_is_named_by_steam_and_goes_in_without_it() {
        let (g, f, src) = fake(1);
        g.list_heard(&*src, Ok(json!({ "games": [{ "id": "00000000000000a1", "name": "knox", "game": "project-zomboid", "boxKey": hex::encode([2u8; 32]) }] })));
        let add = |on: Value, what: &str| {
            *f.mods.lock().unwrap() = Some(Ok(on));
            f.sent.lock().unwrap().clear();
            let r = g.mod_add(&*src, "00000000000000a1", what);
            (r, f.sent.lock().unwrap().clone())
        };
        let new = json!({ "mods": [], "ids": true });
        let (r, sent) = add(new.clone(), "https://steamcommunity.com/sharedfiles/filedetails/?id=222");
        assert_eq!((r.unwrap(), sent), (json!({ "restart": true }), vec![json!({ "do": "mod-id", "mod": "222", "title": "Tools", "names": ["Alpha", "Beta"] })]));
        // Steam away: in without its name
        assert_eq!(add(new.clone(), "333").1, vec![json!({ "do": "mod-id", "mod": "333", "title": "", "names": [] })]);
        // another game's, or no id at all: nothing is asked of the box
        let (r, sent) = add(new.clone(), "444");
        assert!(r.unwrap_err().contains("another game") && sent.is_empty());
        let (r, sent) = add(new, "Tools");
        assert!(r.unwrap_err().contains("a number") && sent.is_empty());
        let (r, sent) = add(json!({ "mods": [], "files": true }), "222");
        assert!(r.unwrap_err().contains("its Mods tab says how") && sent.is_empty());
        let shown = mods_shown(catalogue().game("project-zomboid"), &json!({ "mods": [{ "name": "222" }] }));
        assert_eq!(shown[0]["page"], "https://steamcommunity.com/sharedfiles/filedetails/?id=222");
    }

    #[test]
    fn a_download_that_stops_leaves_the_file_it_was_to_replace() {
        let (g, f, src) = fake(1);
        let tmp = tempfile::tempdir().unwrap();
        g.list_heard(&*src, f.controller("", &Value::Null));
        let to = tmp.path().join("world.zip");
        std::fs::write(&to, b"last week's world").unwrap();
        let asked = json!({ "version": "1.1" });
        let names = || std::fs::read_dir(tmp.path()).unwrap().map(|e| e.unwrap().file_name()).collect::<Vec<_>>();
        *f.pieces.lock().unwrap() = vec![Ok((b"new ".to_vec(), 9)), Err("the box stopped answering".into())];
        assert!(g.download(&*src, "00000000000000a1", &asked, &to).is_err());
        assert_eq!(std::fs::read(&to).unwrap(), b"last week's world");
        assert_eq!(names(), ["world.zip"]);
        *f.pieces.lock().unwrap() = vec![Ok((b"new ".to_vec(), 9)), Ok((b"world".to_vec(), 9))];
        assert_eq!(g.download(&*src, "00000000000000a1", &asked, &to).unwrap()["bytes"], 9);
        assert_eq!(std::fs::read(&to).unwrap(), b"new world");
        assert_eq!(names(), ["world.zip"]);
    }

    fn fake(now: u64) -> (&'static Games, Arc<Fake>, Arc<dyn Source>) {
        let f = Arc::new(Fake { now: now.into(), ..Fake::default() });
        (Box::leak(Box::default()), f.clone(), f)
    }

    fn empty(g: &Games) -> bool {
        g.state.with(|| Some(1), |st| !st.loaded && !st.taking && st.list.is_none() && st.heard.is_empty() && st.took.is_empty() && st.configuring.is_empty()).unwrap()
    }

    // A running server's game saves and stops before its VM is told to go
    // off; a refused change starts it again; one already off is not asked;
    // Start starts the game too, its VM up or not
    #[test]
    fn the_game_stops_before_its_server_does() {
        let (g, f, src) = fake(1_000);
        let id = "00000000000000a1";
        g.load(&src, "ann");
        let running = |on: bool| g.at(&*src, |st| st.list = Some(json!({ "games": [{ "id": id, "name": "craft", "game": "minecraft", "running": on, "boxKey": hex::encode([2u8; 32]) }] }))).unwrap();
        let did = |what: &str| {
            f.did.lock().unwrap().clear();
            let _ = g.change(&*src, id, json!({ "id": id, "do": what }), false);
            f.did.lock().unwrap().clone()
        };
        for what in ["stop", "restart", "delete", "resize"] {
            running(true);
            assert_eq!(did(what), ["game stop", "controller"], "{what}");
        }
        running(false);
        assert_eq!(did("delete"), ["controller"]);
        running(true);
        assert_eq!(did("start"), ["controller", "game start"]);
        f.refuses.store(true, std::sync::atomic::Ordering::SeqCst);
        running(true);
        assert_eq!(did("stop"), ["game stop", "controller", "game start"]);
    }

    // A box that hangs up, one that never answers, one whose game did not
    // stop: the server goes on until the person says to end it anyway. One
    // that saved ends at once, and one let go of never by a late answer
    #[test]
    fn the_page_is_never_given_the_list_of_members() {
        let (g, f, src) = fake(1_000);
        let id = "00000000000000a1";
        g.load(&src, "ann");
        g.at(&*src, |st| st.list = Some(json!({ "games": [{ "id": id, "name": "craft", "game": "minecraft", "boxKey": hex::encode([2u8; 32]) }] }))).unwrap();
        // m3 is on this server; m4 is a member who has nothing to do with it
        f.signed.lock().unwrap().push([3; 32]);
        let page = g.handle(src.clone(), &json!({ "do": "server", "id": id })).unwrap();
        assert!(page.get("members").is_none());
        assert_eq!(page["known"], json!([]));
        assert!(!page.to_string().contains(&hex::encode([4u8; 32])) && !page.to_string().contains("m4"), "{page}");
        for bad in ["", "m", "M4", &hex::encode([4u8; 32])] {
            assert!(g.handle(src.clone(), &json!({ "do": "invite", "id": id, "who": bad })).is_err(), "{bad}");
        }
        g.handle(src.clone(), &json!({ "do": "invite", "id": id, "who": " m4 " })).unwrap();
        assert!(f.signed.lock().unwrap().contains(&[4; 32]));
    }

    // A manager is offered what goes through: never the invite list, which the
    // owner's device signs, nor what needs a VM that only its owner brings up
    #[test]
    fn a_manager_is_offered_what_goes_through() {
        let (g, f, src) = fake(1_000);
        f.manages.store(true, std::sync::atomic::Ordering::SeqCst);
        let id = "craft.sam";
        let can = |status: Value| {
            *f.status.lock().unwrap() = status;
            g.handle(src.clone(), &json!({ "do": "server", "id": id, "again": true })).unwrap();
            g.handle(src.clone(), &json!({ "do": "server", "id": id })).unwrap()["can"].clone()
        };
        let on = |c: &Value, names: &[&str]| names.iter().map(|n| c[*n].as_bool().unwrap_or_else(|| panic!("{n}"))).collect::<Vec<_>>();
        let vm = ["start", "modsNow", "backUp", "rollBack"];

        let up = can(json!({ "vm": true, "spec": true, "status": { "status": "running" }, "game": "minecraft" }));
        assert_eq!(on(&up, &vm), [true; 4]);
        assert_eq!(on(&up, &["startStop", "settings", "console", "kick", "worlds"]), [true; 5]);
        assert_eq!(on(&up, &["invite", "delete", "upload"]), [false; 3]);
        for refused in ["invite", "manager", "revoke"] {
            assert_eq!(g.handle(src.clone(), &json!({ "do": refused, "id": id, "who": "m4" })).unwrap_err(), "only the server's owner may", "{refused}");
        }

        let off = can(json!({ "vm": false, "status": null, "want_running": false, "asleep": false, "game": "minecraft" }));
        assert_eq!(on(&off, &vm), [false; 4], "its owner turned it off");

        // asleep: Start wakes it as a player's packet does, and asks nothing of a game that is not there
        let asleep = can(json!({ "vm": false, "status": null, "want_running": true, "asleep": true, "game": "minecraft" }));
        assert_eq!(on(&asleep, &vm), [true, false, false, false]);
        f.did.lock().unwrap().clear();
        g.handle(src.clone(), &json!({ "do": "start", "id": id })).unwrap();
        assert_eq!(*f.poked.lock().unwrap(), ["craft.sam.internal"]);
        assert!(!f.did.lock().unwrap().iter().any(|d| d == "game start"));
    }

    // most games do not say who is on: that is never told as nobody
    #[test]
    fn a_game_that_does_not_say_who_is_on_is_not_said_to_be_empty() {
        let (g, f, src) = fake(1_000);
        f.manages.store(true, std::sync::atomic::Ordering::SeqCst);
        let page = |status: Value, players: Value| {
            *f.status.lock().unwrap() = status;
            *f.players.lock().unwrap() = Some(players);
            g.handle(src.clone(), &json!({ "do": "server", "id": "craft.sam", "again": true })).unwrap();
            g.handle(src.clone(), &json!({ "do": "server", "id": "craft.sam" })).unwrap()["online"].clone()
        };
        let up = || json!({ "vm": true, "spec": true, "status": { "status": "running" }, "game": "valheim" });
        assert_eq!(page(up(), json!({ "players": null })), Value::Null);
        assert_eq!(page(up(), json!({ "players": [] })), json!([]));
        assert_eq!(page(up(), json!({ "players": ["ana"] })), json!(["ana"]));
    }

    // a deleted server is Restore's and Delete forever's until it is gone:
    // the list has it, apart from the ones that run or could
    #[test]
    fn a_deleted_server_stays_listed_until_it_is_gone() {
        let (g, _, src) = fake(1_000);
        g.load(&src, "ann");
        let server = |id: &str, name: &str, more: Value| {
            let mut c = json!({ "id": id, "name": name, "game": "minecraft", "boxKey": hex::encode([2u8; 32]), "trashed": 0 });
            c.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            c
        };
        g.at(&*src, |st| {
            st.asked = Some(1_000);
            st.list = Some(json!({ "games": [server("00000000000000a1", "craft", json!({})), server("00000000000000a2", "old", json!({ "trashed": 900 })),
                server("00000000000000a3", "going", json!({ "trashed": 900, "purging": true }))] }));
        }).unwrap();
        let l = g.servers(&src).unwrap();
        let ids = |v: &Value| v.as_array().unwrap_or(&vec![]).iter().map(|s| (s["name"].as_str().unwrap().to_string(), s["state"]["state"].as_str().unwrap().to_string())).collect::<Vec<_>>();
        assert_eq!(ids(&l["mine"]).iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["craft"]);
        assert_eq!(ids(&l["trash"]), [("old".to_string(), "trash".to_string()), ("going".to_string(), "purging".to_string())]);
    }

    #[test]
    fn a_new_server_takes_no_name_an_earlier_one_left_people_on() {
        let (g, f, src) = fake(1_000);
        let thing = |n: &str| commonty_accounts_guests::game_thing(&[1; 32], n);
        let asked = |id: &str| {
            let _ = g.handle(src.clone(), &json!({ "do": "create", "game": id, "settings": {} }));
            f.asked_name.lock().unwrap().clone()
        };
        f.listed.lock().unwrap().push(thing("valheim"));
        f.granted.lock().unwrap().push(thing("valheim-2"));
        let (first, second) = (asked("valheim"), asked("valheim"));
        assert!(first.starts_with("valheim-") && second.starts_with("valheim-") && first != second, "{first} {second}");
        for n in [first, second] {
            assert!(n != "valheim-2" && listed(&*src, &thing(&n)).is_empty(), "no one invited before is on the new server");
        }
    }

    // a new server's thing, made while this device holds `before`; `after`
    // then arrives. Whoever is on it is returned: nobody may be
    fn who_is_on_a_new_server(before: impl Fn(&Fake, &str), after: impl Fn(&Fake, &str)) -> Vec<String> {
        let (g, f, src) = fake(1_000);
        let thing = |n: &str| commonty_accounts_guests::game_thing(&[1; 32], n);
        // the name an earlier server of this game had
        let earlier = thing("valheim");
        before(&f, &earlier);
        let _ = g.handle(src.clone(), &json!({ "do": "create", "game": "valheim", "settings": {} }));
        let new = thing(&f.asked_name.lock().unwrap());
        after(&f, &earlier);
        listed(&*src, &new).into_iter().chain(src.players_of(&new).into_iter().map(|p| p.0)).collect()
    }

    fn list_arrives(f: &Fake, thing: &str) {
        f.garbled.lock().unwrap().clear();
        f.listed.lock().unwrap().push(thing.into());
    }

    // a new device, or offline: the lists are not here yet
    #[test]
    fn with_no_lists_a_new_server_has_its_owner_alone() {
        assert!(who_is_on_a_new_server(|_, _| {}, list_arrives).is_empty());
    }

    #[test]
    fn with_a_list_that_does_not_read_a_new_server_has_its_owner_alone() {
        assert!(who_is_on_a_new_server(|f, t| f.garbled.lock().unwrap().push(t.into()), list_arrives).is_empty());
    }

    #[test]
    fn an_older_list_arriving_late_puts_nobody_on_a_new_server() {
        // the list of the server before this one is here, the one of the
        // server before that is not
        let older = |f: &Fake, _: &str| list_arrives(f, &commonty_accounts_guests::game_thing(&[1; 32], "valheim-2"));
        assert!(who_is_on_a_new_server(older, list_arrives).is_empty());
    }

    #[test]
    fn a_guests_grant_arriving_late_puts_nobody_on_a_new_server() {
        assert!(who_is_on_a_new_server(|_, _| {}, |f, t| f.granted.lock().unwrap().push(t.into())).is_empty());
    }

    #[test]
    fn settings_a_box_leaves_unanswered_stay_as_last_heard() {
        let old = || Heard { settings: json!({ "settings": { "A": "1" } }), backups: json!({ "backups": [] }), players: json!({ "players": ["ana"] }), ..Heard::default() };
        let now = Heard { players: json!({ "players": [] }), ..Heard::default() }.after(old(), true);
        assert_eq!((now.settings, now.backups, now.players), (old().settings, old().backups, json!({ "players": [] })));
        let newer = Heard { settings: json!({ "settings": { "A": "2" } }), ..Heard::default() }.after(old(), true);
        assert_eq!(newer.settings["settings"]["A"], "2");
        let silent = Heard { error: Some("its box did not answer".into()), ..Heard::default() }.after(old(), true);
        assert_eq!((silent.settings, silent.players), (old().settings, Value::Null));
    }

    // a box that stops answering takes who is on with it, never what it said
    // before; Try again asks it at once
    #[test]
    fn what_a_silent_box_said_stays_and_try_again_asks_at_once() {
        let (g, f, src) = fake(1_000);
        let id = "00000000000000a1";
        g.load(&src, "ann");
        g.at(&*src, |st| {
            st.asked = Some(1_000);
            st.list = Some(json!({ "games": [{ "id": id, "name": "craft", "game": "minecraft", "running": true, "boxKey": hex::encode([2u8; 32]) }] }));
            st.heard.insert(id.into(), Heard { at: 1_000, mods: json!({ "mods": [{ "name": "lithium" }] }), settings: json!({ "auto_stop": { "enabled": true, "after_secs": 420 } }), backups: json!({ "backups": [{ "save": 3 }], "failed": "no world found", "moved_back": "the game did not start with that world" }), ..Heard::default() });
        }).unwrap();
        f.silent.store(true, std::sync::atomic::Ordering::SeqCst);
        f.now.store(2_000, std::sync::atomic::Ordering::SeqCst);
        let page = || g.handle(src.clone(), &json!({ "do": "server", "id": id })).unwrap();
        page();
        let p = page();
        assert_eq!((&p["unheard"], &p["why"]), (&json!(true), &json!("its box did not answer")), "{p}");
        assert_eq!(p["mods"], json!([{ "name": "lithium" }]));
        assert_eq!(p["backups"], json!([{ "save": 3 }]));
        assert_eq!(p["backupFailed"], "no world found", "its box made none");
        assert_eq!(p["rollFailed"], "the game did not start with that world");
        assert_eq!(p["autoStopMins"], 7);
        let asks = || f.waited.lock().unwrap().iter().filter(|(what, _)| what == "status").count();
        let before = asks();
        page();
        assert_eq!(asks(), before, "not asked again so soon");
        g.handle(src.clone(), &json!({ "do": "server", "id": id, "again": true })).unwrap();
        assert_eq!(asks(), before + 1);
    }

    #[test]
    fn start_brings_a_failed_game_up_again() {
        let (g, f, src) = fake(1_000);
        let id = "00000000000000a1";
        g.load(&src, "ann");
        let go = |status: Value| {
            g.at(&*src, |st| {
                st.list = Some(json!({ "games": [{ "id": id, "name": "craft", "game": "minecraft", "running": true, "boxKey": hex::encode([2u8; 32]) }] }));
                st.heard.insert(id.into(), Heard { at: 1_000, status, ..Heard::default() });
            }).unwrap();
            f.did.lock().unwrap().clear();
            g.handle(src.clone(), &json!({ "do": "start", "id": id })).unwrap();
            f.did.lock().unwrap().clone()
        };
        let failed = json!({ "vm": true, "spec": true, "status": { "status": "failed", "why": "the game exited, 3 times" }, "want_running": true });
        assert_eq!(go(failed), ["game stop", "game start"]);
        assert_eq!(go(json!({ "vm": false, "status": null, "want_running": false })), ["controller", "game start"]);
    }

    #[test]
    fn a_server_ends_unasked_only_when_its_game_has_saved() {
        let (g, f, src) = fake(1_000);
        let id = "00000000000000a1";
        g.load(&src, "ann");
        let run = || g.at(&*src, |st| st.list = Some(json!({ "games": [{ "id": id, "name": "craft", "game": "minecraft", "running": true, "boxKey": hex::encode([2u8; 32]) }] }))).unwrap();
        let act = |what: &str, anyway: bool| {
            run();
            f.did.lock().unwrap().clear();
            let r = g.handle(src.clone(), &json!({ "do": what, "id": id, "anyway": anyway, "cores": 2, "memoryMib": 6144, "diskGib": 40 })).unwrap();
            (r["unsaved"] == true, f.did.lock().unwrap().clone())
        };
        let hung_up = Err("connection lost".to_string());
        let silent = Err("its box did not answer".to_string());
        for no in [hung_up, silent, Ok(json!({ "status": { "status": "stopping" } })), Ok(Value::Null)] {
            *f.stops.lock().unwrap() = Some(no.clone());
            for what in ["stop", "restart", "delete", "resize"] {
                assert_eq!(act(what, false), (true, vec!["game stop".to_string()]), "{what}: {no:?}");
                assert_eq!(act(what, true), (false, vec!["controller".to_string()]), "{what} anyway: {no:?}");
            }
        }
        // one its server had to end is said to be, and the person goes on
        *f.stops.lock().unwrap() = Some(Ok(json!({ "status": { "status": "stopped" }, "itself": false })));
        run();
        let r = g.handle(src.clone(), &json!({ "do": "stop", "id": id })).unwrap();
        assert_eq!((&r["unsaved"], &r["cut"], &r["late"]), (&json!(true), &json!(true), &json!(false)));
        assert_eq!(act("stop", true), (false, vec!["controller".to_string()]));
        // kept on: a game that stops late is started again
        assert_eq!(act("keep", false), (false, vec!["game start".to_string()]));
        // nothing at all from the box: its game is not even asked to stop
        f.silent.store(true, std::sync::atomic::Ordering::SeqCst);
        f.waited.lock().unwrap().clear();
        assert_eq!(act("stop", false), (true, vec![]));
        assert_eq!(*f.waited.lock().unwrap(), [("status".to_string(), Duration::from_secs(20))]);
        f.silent.store(false, std::sync::atomic::Ordering::SeqCst);
        *f.stops.lock().unwrap() = None;
        f.waited.lock().unwrap().clear();
        for with in ["dont-wait", "keep"] {
            let s = src.clone();
            *f.meanwhile.lock().unwrap() = Some(Box::new(move || {
                g.handle(s, &json!({ "do": with, "id": id })).unwrap();
            }));
            run();
            f.did.lock().unwrap().clear();
            let r = g.handle(src.clone(), &json!({ "do": "stop", "id": id })).unwrap();
            assert_eq!((&r["unsaved"], &r["late"]), (&json!(true), &json!(true)), "{with}");
            assert!(!f.did.lock().unwrap().contains(&"controller".to_string()), "{with}");
        }
        // a resize restarts it, and what stops from Settings is no different
        let size = json!({ "do": "resize", "id": id, "cores": 2, "memoryMib": 4096, "diskGib": 20 });
        *f.stops.lock().unwrap() = Some(Err("connection lost".to_string()));
        run();
        f.did.lock().unwrap().clear();
        assert_eq!(g.handle(src.clone(), &size).unwrap()["unsaved"], true);
        assert!(g.stop_all(&src, &[id.to_string()]).unwrap_err().contains("still running"));
        assert!(!f.did.lock().unwrap().contains(&"controller".to_string()));
        for yes in [None, Some(Err("the server is asleep".to_string()))] {
            *f.stops.lock().unwrap() = yes.clone();
            for what in ["stop", "restart", "delete", "resize"] {
                assert_eq!(act(what, false), (false, vec!["game stop".to_string(), "controller".to_string()]), "{what}: {yes:?}");
            }
        }
        assert!(f.waited.lock().unwrap().iter().filter(|w| w.0 == "stop").all(|w| w.1 == Duration::from_secs(60)), "as long as the box gives a game");
        // no place at the box for the ask: put again, for as long at most
        *f.stops.lock().unwrap() = Some(Err("the server is busy".into()));
        let (ended, did) = act("stop", false);
        assert!(ended && (30..=61).contains(&did.len()) && !did.contains(&"controller".to_string()), "{}", did.len());
    }

    // The owner's list takes members only, keeps those already on it, and is
    // never signed afresh over one this device does not hold
    #[test]
    fn a_member_is_added_to_the_owners_invite_list() {
        let (g, f, src) = fake(1_000);
        let id = "00000000000000a1";
        let add = |who: u8| g.invite(&*src, id, &format!("m{who}"));
        g.load(&src, "ann");
        g.at(&*src, |st| st.list = Some(json!({ "games": [{ "id": id, "name": "craft", "game": "minecraft" }] }))).unwrap();
        // the page names nobody met nowhere: members 3 and 4 are no list to pick from
        let page = g.server(&src, id).unwrap();
        assert_eq!(page["known"], json!([]));
        assert!(!page.to_string().contains("m3") && page["members"].is_null());
        add(3).unwrap();
        add(4).unwrap();
        add(4).unwrap();
        assert_eq!(*f.signed.lock().unwrap(), [[3; 32], [4; 32]]);
        assert!(add(9).is_err(), "not a member");
        assert!(add(1).is_err(), "the owner");
        assert!(g.invite(&*src, "craft.bo", "m3").is_err(), "not the owner's");
        let set = |who: [u8; 32], on| g.manager(&*src, id, &hex::encode(who), on);
        set([3; 32], true).unwrap();
        assert_eq!((f.signed.lock().unwrap().clone(), f.managing.lock().unwrap().clone()), (vec![[4; 32]], vec![[3; 32]]));
        set([3; 32], false).unwrap();
        assert!(f.managing.lock().unwrap().is_empty() && f.signed.lock().unwrap().contains(&[3; 32]));
        assert!(set([1; 32], true).is_err(), "not on the list");
        f.unheld.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(add(3).is_err());
        assert_eq!(f.signed.lock().unwrap().len(), 2);
    }

    // The pass that takes backups, locked in the middle of what it asks the
    // controller, and of what it asks a box: nothing of it is there after
    #[test]
    fn a_pass_begun_before_a_lock_puts_nothing_back() {
        for call in ["controller", "ask"] {
            let (g, f, src) = fake(10_000);
            g.load_for(&src).unwrap();
            *f.lock_at.lock().unwrap() = Some((call, g));
            g.worlds_pass(&src, None);
            assert!(f.here().is_none(), "{call}: never got there");
            assert!(empty(g), "{call}: something came back after the lock");
            // nor does the window's own call, begun before it
            assert_eq!(g.handle(src.clone(), &json!({ "do": "servers" })), Err("locked".into()));
            assert!(empty(g));
        }
    }

    // A new server's settings wait on the disk until its box has them, and
    // go from there at once: given, refused as older, or run out
    #[test]
    fn a_form_is_given_once_and_never_again_after_a_restart() {
        let old = Form { since: 10_000, number: 10_000_000, settings: json!({ "password": "old" }) };
        let kept = |f: &Form| serde_json::to_vec(&json!({ "who": "ann", "list": { "games": [{ "id": "00000000000000a1", "name": "craft", "game": "minecraft", "boxKey": hex::encode([2u8; 32]) }] },
            "configuring": { "00000000000000a1": f } })).unwrap();
        for (says, now, given) in [
            (Ok(json!({ "number": 10_000_000u64 })), 10_100, 1),
            (Err(NEWER.to_string()), 10_100, 1),
            // too old: not even tried
            (Ok(json!({})), 10_000 + CONFIGURE_FOR + 1, 0),
        ] {
            let (g, f, src) = fake(now);
            f.keep(&kept(&old));
            *f.says.lock().unwrap() = Some(says.clone());
            g.load_for(&src).unwrap();
            assert_eq!(f.given.lock().unwrap().len(), given, "{says:?}");
            assert!(f.kept_now().configuring.is_empty(), "{says:?}: still on the disk");
            // the app quits here and starts again: nothing is given again
            let g2: &'static Games = Box::leak(Box::default());
            g2.load_for(&src).unwrap();
            assert_eq!(f.given.lock().unwrap().len(), given, "{says:?}: given again");
        }
        // locked before the box has it: it is still on the disk
        let (g, f, src) = fake(10_100);
        f.keep(&kept(&old));
        *f.says.lock().unwrap() = Some(Err("its box did not answer".into()));
        *f.lock_at.lock().unwrap() = Some(("ask", g));
        g.load_for(&src).unwrap();
        assert_eq!(f.kept_now().configuring["00000000000000a1"], old);
    }

    // a box from before a setting still gives the server the others
    #[test]
    fn a_setting_its_box_does_not_know_keeps_no_server_waiting() {
        let (g, f, src) = fake(1_000);
        g.list_heard(&*src, Ok(json!({ "games": [{ "id": "00000000000000a1", "name": "craft", "game": "minecraft", "boxKey": hex::encode([2u8; 32]) }] })));
        *f.unknown.lock().unwrap() = vec!["GAMEMODE".into(), "WHITELIST".into()];
        *f.says.lock().unwrap() = Some(Ok(json!({ "number": 1 })));
        g.configure(&*src, "00000000000000a1", &json!({ "settings": { "GAMEMODE": "creative", "VANILLA_VERSION": "1.21.1", "WHITELIST": "true" } })).unwrap();
        assert_eq!(f.given.lock().unwrap().iter().map(|(_, s)| s["settings"].clone()).collect::<Vec<_>>(), [json!({ "VANILLA_VERSION": "1.21.1" })]);
        // any other refusal is said
        *f.says.lock().unwrap() = Some(Err("Server Version is too long".into()));
        assert!(g.configure(&*src, "00000000000000a1", &json!({ "settings": { "VANILLA_VERSION": "x" } })).is_err());
    }

    // a form saved by hand goes over the waiting one, whatever the clocks say
    #[test]
    fn a_newer_form_has_a_higher_number() {
        assert_eq!(next_number(10, &Value::Null), 10_000);
        assert_eq!(next_number(10, &json!({ "number": 9_999_999u64 })), 10_000_000, "after what the box has, with a clock behind");
    }

    // a list under the earlier name is taken over once, and no list is lost
    #[test]
    fn a_list_under_the_earlier_name_is_sealed_and_gone_at_the_next_unlock() {
        let tmp = tempfile::tempdir().unwrap();
        let key = commonty_storage::keys::FileDeviceKey::from_secret([7; 32]);
        let (plain, sealed) = (tmp.path().join(KEPT_BEFORE), tmp.path().join(KEPT));
        let list = br#"{"who":"ann","list":{"games":[{"name":"craft"}]}}"#;
        std::fs::write(&plain, list).unwrap();
        seal_before(tmp.path(), &key).unwrap();
        assert!(!plain.exists());
        assert!(!std::fs::read(&sealed).unwrap().windows(5).any(|w| w == b"craft"));
        assert_eq!(read_sealed(tmp.path(), &key).unwrap().as_deref(), Some(&list[..]));
        // nothing to do; and a newer sealed list is not written over by an old one
        seal_before(tmp.path(), &key).unwrap();
        std::fs::write(&plain, b"older").unwrap();
        seal_before(tmp.path(), &key).unwrap();
        assert!(!plain.exists());
        assert_eq!(read_sealed(tmp.path(), &key).unwrap().as_deref(), Some(&list[..]));
        // a sealed list this key cannot open: an error, and the plain one stays
        std::fs::write(&sealed, b"damaged").unwrap();
        std::fs::write(&plain, list).unwrap();
        assert!(seal_before(tmp.path(), &key).is_err());
        assert!(plain.exists());
    }

    // what the app sends is what the box and its transport take: every ask
    // passed on (game::needs), the settings as the box reads them
    #[test]
    fn a_refusal_is_said_without_its_code() {
        assert_eq!(said("403: not-changed: a disk only grows".into()), "a disk only grows");
        assert_eq!(said("not signed in".into()), "not signed in");
    }

    // what Settings, Apps lists: the servers that run, until one is stopped
    #[test]
    fn the_servers_that_run_are_the_ones_listed() {
        let (g, _, src) = fake(1_000);
        g.load(&src, "ann");
        let entry = |id: &str, running: bool, trashed: u64| json!({ "id": id, "name": id, "game": "minecraft", "running": running, "trashed": trashed });
        g.at(&*src, |st| st.list = Some(json!({ "games": [entry("a1", true, 0), entry("b2", false, 0), entry("c3", true, 5)] }))).unwrap();
        assert_eq!(g.running(&*src), [json!({ "id": "a1", "name": "a1" })]);
        g.stopped(&*src, &entry("a1", false, 0));
        assert!(g.running(&*src).is_empty());
    }

    #[test]
    fn a_blocked_persons_servers_are_not_listed_but_one_lent_to_is() {
        let (g, f, src) = fake(1_000);
        let of = |who: u8, name: &str| Invited { node: format!("{name}.x{who}"), name: name.into(), owner: format!("x{who}"), owner_key: [who; 32],
            carrier: [2; 32], thing: commonty_accounts_guests::game_thing(&[who; 32], name), place: Place::Player };
        *f.invites_me.lock().unwrap() = vec![of(7, "one"), of(7, "lent"), of(8, "other")];
        let listed = || {
            let v = g.handle(src.clone(), &json!({ "do": "servers" })).unwrap();
            v["invited"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(listed(), ["one", "lent", "other"]);
        g.at(&*src, |st| st.list = Some(json!({ "games": [], "chippedIn": [{ "server": of(7, "lent").thing }] }))).unwrap();
        *f.blocks.lock().unwrap() = vec![[7; 32]];
        assert_eq!(listed(), ["lent", "other"]);
        f.blocks.lock().unwrap().clear();
        assert_eq!(listed(), ["one", "lent", "other"], "unblocked");
    }

    // from somebody who is no friend, whatever the window does with it
    #[test]
    fn an_invitation_is_asked_about_first() {
        let (g, f, src) = fake(1_000);
        let of = |who: u8, name: &str| Invited { node: format!("{name}.x{who}"), name: name.into(), owner: format!("x{who}"), owner_key: [who; 32],
            carrier: [2; 32], thing: commonty_accounts_guests::game_thing(&[who; 32], name), place: Place::Player };
        *f.offered.lock().unwrap() = vec![of(7, "one"), of(8, "two"), of(7, "lent")];
        let ask = |v: Value| g.handle(src.clone(), &v);
        let list = |v: &Value, what: &str| v[what].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        g.load(&src, "ann");
        f.refuses.store(true, std::sync::atomic::Ordering::SeqCst);
        g.at(&*src, |st| st.list = Some(json!({ "games": [] }))).unwrap();
        let v = ask(json!({ "do": "servers" })).unwrap();
        assert_eq!((list(&v, "invited"), list(&v, "offers")), (vec![], vec!["one".into(), "two".into(), "lent".into()]));
        for what in ["server", "join", "start", "stop", "restart", "keep", "console", "command", "kick", "say", "modSearch", "chipIn", "takeBack", "backupNow"] {
            assert!(ask(json!({ "do": what, "id": "one.x7", "again": true, "name": "x", "memoryMib": 1024, "cores": 0 })).is_err(), "{what}");
        }
        assert!(f.waited.lock().unwrap().is_empty() && f.poked.lock().unwrap().is_empty(), "before the yes");

        let v = ask(json!({ "do": "agree", "id": "one.x7" })).unwrap();
        assert_eq!((list(&v, "invited"), list(&v, "offers")), (vec!["one".into()], vec!["two".into(), "lent".into()]));
        assert_eq!(f.waited.lock().unwrap().len(), 1, "that one alone");
        ask(json!({ "do": "agree", "id": "one.x7" })).unwrap();
        // one lent memory to is one's own doing; a blocked person's is not shown
        g.at(&*src, |st| st.list = Some(json!({ "games": [], "chippedIn": [{ "server": of(7, "lent").thing }] }))).unwrap();
        *f.blocks.lock().unwrap() = vec![[8; 32]];
        let v = ask(json!({ "do": "servers" })).unwrap();
        assert_eq!((list(&v, "invited"), list(&v, "offers")), (vec!["one".into(), "lent".into()], vec![]));
        assert!(ask(json!({ "do": "agree", "id": "two.x8" })).is_err());
    }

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
        use commonty_accounts_guests::access::Action as A;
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
        assert_eq!(new_name(v, [0x3f, 0xa9, 0xc1]), "valheim-3fa9c1");
        assert_eq!(new_name(g("minecraft"), [0, 0, 1]), "minecraft-000001");
        // a chosen one, as an address can have it, and never without the ending
        assert_eq!(named(v, " Friday Night! ", [0, 0, 1]), "friday-night-000001");
        assert_eq!(named(v, "🎲", [0, 0, 1]), "valheim-000001");
        assert_eq!(named(v, &"a".repeat(80), [0, 0, 1]).len(), 40);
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
        use commonty_app_device::ask_pace::{LIST_BUSY_EVERY, LIST_EVERY};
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
}

// What a sync holding the storage would have refused is kept by core's saves
#[cfg(all(test, unix))]
mod kept_when_busy {
    use super::*;
    use commonty_app_device::testing::{alone, hold_client, PIN};

    // The release and this version wrote the list in turn in one folder
    #[test]
    fn a_folder_two_versions_worked_in_has_the_last_list() {
        crate::register();
        commonty_app_device::testing::between(|d| {
            assert_eq!(Live::new(d).store_read(".commonty/games/1/worlds.json").unwrap().unwrap(), b"three");
        });
    }

    // The list of a game's backups changed by an app that ends at every step,
    // also while a sync has the storage
    #[test]
    fn a_backup_list_is_there_whichever_step_the_app_ends_at() {
        use commonty_app_device::device::Device;
        use commonty_app_device::testing::ended_at_every_step;
        crate::register();
        const LIST: &str = ".commonty/games/1/worlds.json";
        let live = |d: &Device| Live::new(d);
        let before = |d: &Device| live(d).store_write(LIST, b"one").unwrap();
        let shows = |d: &Device| format!("{:?} {:?}", live(d).store_read(LIST).unwrap(), live(d).store_list(".commonty/games/"));
        ended_at_every_step(&before, &|d| live(d).store_write(LIST, b"two"), &shows);
        ended_at_every_step(
            &before,
            &|d| {
                let _sync = hold_client(d);
                live(d).store_write(LIST, b"two")
            },
            &shows,
        );
    }

    // another device's version of a file this one writes whole is never let
    // go unread, a sync under way or not
    #[test]
    fn a_copy_beside_a_file_stays_when_it_is_written() {
        crate::register();
        let (one, other) = (".commonty/games/1/worlds.json", ".commonty/games/2/worlds.json");
        commonty_app_device::testing::a_copy_stays_beside_a_write("games", one, other, &|d, n, b| Live::new(d).store_write(n, b), &|d, n| Live::new(d).store_read(n)?.ok_or_else(|| "not there".into()));
    }

    #[test]
    fn a_backup_list_is_kept_and_a_world_waits_while_a_sync_holds_the_storage() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let live = Live::new(&d);
        let list = ".commonty/games/1/worlds.json";
        live.store_write(list, b"one").unwrap();

        let sync = hold_client(&d);
        live.store_write(list, b"two").unwrap();
        assert_eq!(live.store_read(list).unwrap().unwrap(), b"two", "read back at once");
        let world = tmp.path().join("world.zip");
        std::fs::write(&world, b"the world").unwrap();
        // a world waits the sync out
        let let_go = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(2));
            drop(sync);
        });
        live.store_put(".commonty/games/1/world.zip", &world).unwrap();
        let_go.join().unwrap();
        d.with_client_mut(|c| {
            assert_eq!(c.get(list).map_err(|e| e.to_string())?, b"two");
            assert_eq!(c.get(".commonty/games/1/world.zip").map_err(|e| e.to_string())?, b"the world");
            Ok(())
        })
        .unwrap();
    }
}
