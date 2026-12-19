// Game servers on this box (docs/design/games.md; compute.md, Interfaces for
// other services): computers whose OS is `games`. The runner in each VM is
// reached on its game channel (`Dirs::game`, the guest's
// /dev/virtio-ports/commonty.game.0), through a pipe running as the
// computer's user, as QMP and the guest agent are; every talk has a deadline
// and a cap, one at a time per server, and nothing the runner says is
// trusted beyond the one server it speaks for.
//
// - The owner's settings for a server (`configure`) are kept root-only in
//   its state directory, beside its disks; its spec is made from them and
//   the catalogue and sent whenever its runner says it has none (after each
//   VM start). A server with no settings yet waits, and says so.
// - Every few seconds each running server's status is read. When its runner
//   says auto-stop stopped the game (`asleep`), the box copies its newest
//   backup out, shuts the VM down and marks it asleep: still the owner's
//   running, so it keeps its room, but off until a player wakes it.
// - `wake.sock`: the network's word that a packet came for an asleep
//   server's node; it is started once, however many words come.
// - `game.sock`: the app's requests for a server, passed by the storage
//   service once it has decided who may ask what (commonty-storage-net).

use crate::computer::Os;
use crate::host::{self, Config, Host, Record, State};
use crate::order::Order;
use crate::qmp;
use commonty_games_core::catalogue::Catalogue;
use commonty_games_core::spec::{self, Kept, Settings};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Seek, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// the server's settings, beside its disks
pub const SETTINGS: &str = "game.json";
/// the newest backup, taken out when it went to sleep, and what it is
const ASLEEP_COPY: &str = "asleep.zip";
const ASLEEP_META: &str = "asleep.json";
/// a request or an answer on game.sock, and an answer from a runner
pub const LINE_MAX: u64 = 8 << 20;
/// a piece of a backup, either way (the runner's own)
pub const PIECE: u64 = 4 << 20;
/// the asleep copy, at most
pub const COPY_MAX: u64 = 2 << 30;
/// how often each running server's status is read
pub const WATCH_EVERY: Duration = Duration::from_secs(5);
const STATUS_WAIT: Duration = Duration::from_secs(10);
const STATUS_CAP: u64 = 64 << 10;
/// how long a request waits for the one before it on the same server
const QUEUE_WAIT: Duration = Duration::from_secs(20);
/// answers passed over before the one asked for, at most
const SKIPPED_MAX: usize = 64;

/// What only one may hold at a time per server: its channel, or its wake
#[derive(Default)]
pub struct OneAtATime {
    held: Mutex<BTreeSet<String>>,
    freed: Condvar,
}

pub struct Held {
    set: Arc<OneAtATime>,
    id: String,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.set.held.lock().unwrap_or_else(|p| p.into_inner()).remove(&self.id);
        self.set.freed.notify_all();
    }
}

impl OneAtATime {
    /// Held until dropped; None if another holds it for longer than `wait`
    pub fn take(self: &Arc<Self>, id: &str, wait: Duration) -> Option<Held> {
        let until = Instant::now() + wait;
        let mut held = self.held.lock().unwrap_or_else(|p| p.into_inner());
        while held.contains(id) {
            let left = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
            held = self.freed.wait_timeout(held, left).unwrap_or_else(|p| p.into_inner()).0;
        }
        held.insert(id.to_string());
        Some(Held { set: self.clone(), id: id.to_string() })
    }
}

pub struct Games {
    pub catalogue: Catalogue,
    pub channels: Arc<OneAtATime>,
    pub waking: Arc<OneAtATime>,
}

impl Default for Games {
    fn default() -> Self {
        Games { catalogue: commonty_games_core::catalogue::bundled(), channels: Default::default(), waking: Default::default() }
    }
}

/// The game server on this box that carries `node`, in or out of Trash
pub fn server_of<'a>(state: &'a State, node: &str) -> Option<&'a Record> {
    state.computers.values().find(|r| r.settings.os == Os::Games && r.settings.networks.iter().any(|n| n.node == node))
}

/// Whether a player's packet may start it: only asleep, never one its owner
/// stopped, nor one in Trash
pub fn wakeable(r: &Record) -> Result<(), String> {
    if r.trashed.is_some() || !r.running || !r.asleep {
        return Err("that server is not asleep on this box".into());
    }
    Ok(())
}

/// The memory the game is told it has: the VM's, less the system's share
pub fn memory_mib(r: &Record) -> u32 {
    let mib = r.settings.memory >> 20;
    (mib - (mib / 4).min(512)).min(u64::from(u32::MAX)) as u32
}

/// How long a runner request may take
pub fn deadline(req: &Value) -> Duration {
    Duration::from_secs(match req["do"].as_str() {
        // a stop is the game's minute, then the world copied
        Some("stop" | "save" | "rollback" | "restore" | "whitelist" | "backup-read" | "backup-write") => 180,
        Some("mod-install") => 120,
        _ => 30,
    })
}

fn random(b: &mut [u8]) {
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(b)).expect("the system's random bytes");
}

fn settings_path(c: &Config, id: &str) -> PathBuf {
    host::dirs(c, id).disks.join(SETTINGS)
}

/// The settings the box keeps for a server; None before its owner gave any
pub fn kept(c: &Config, id: &str) -> Result<Option<Kept>, String> {
    match fs::read(settings_path(c, id)) {
        Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| format!("{SETTINGS}: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn keep(c: &Config, id: &str, k: &Kept) -> Result<(), String> {
    let bytes = serde_json::to_vec(k).map_err(|e| e.to_string())?;
    host::replace_file(&settings_path(c, id), &bytes, host::own_uid(), 0o600)
}

/// The answer carrying `id` among the lines `next` reads: answers left from
/// a line closed early are passed over, a bounded number of them
pub fn pick(mut next: impl FnMut() -> Result<Vec<u8>, String>, id: u64) -> Result<Value, String> {
    for _ in 0..SKIPPED_MAX {
        let line = next()?;
        let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };
        if v["id"].as_u64() != Some(id) {
            continue;
        }
        return match v.get("ok") {
            Some(ok) => Ok(ok.clone()),
            None => Err(v["error"].as_str().unwrap_or("the runner refused").chars().filter(|c| !c.is_control()).take(300).collect()),
        };
    }
    Err("the runner sent too much".into())
}

static NEXT: AtomicU64 = AtomicU64::new(1);

/// One request to a server's runner over its game channel, within `limit`,
/// its answer at most `cap` bytes
pub fn ask(c: &Config, r: &Record, req: &Value, limit: Duration, cap: u64) -> Result<Value, String> {
    let mut req = req.clone();
    let id = (host::now() << 20) | (NEXT.fetch_add(1, Ordering::Relaxed) & 0xfffff);
    req["id"] = json!(id);
    let mut line = qmp::pipe(&host::dirs(c, &r.settings.id).game(), r.uid, limit)?;
    line.send_line(req.to_string().as_bytes())?;
    pick(|| line.read_capped(cap), id)
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let s = s.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for chunk in s.chunks(4) {
        if chunk.len() == 1 {
            return None;
        }
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        out.extend_from_slice(&n.to_be_bytes()[1..chunk.len()]);
    }
    Some(out)
}

/// The newest backup copied out of the VM into its state directory, a piece
/// at a time, before the VM goes off
fn copy_out(c: &Config, r: &Record) -> Result<(), String> {
    let list = ask(c, r, &json!({"do": "backups"}), STATUS_WAIT, LINE_MAX)?;
    let newest = list["backups"].as_array().and_then(|b| b.last()).ok_or("no backup to take out")?;
    let save = newest["save"].as_u64().ok_or("an odd backup")?;
    let dir = host::dirs(c, &r.settings.id).disks;
    let part = dir.join(format!("{ASLEEP_COPY}.part"));
    let _ = fs::remove_file(&part);
    host::create_file(&part, b"", host::own_uid(), 0o600)?;
    let mut f = fs::OpenOptions::new().append(true).custom_flags(libc::O_NOFOLLOW).open(&part).map_err(|e| e.to_string())?;
    let mut offset = 0u64;
    let copied = loop {
        let p = ask(c, r, &json!({"do": "backup-read", "save": save, "offset": offset}), deadline(&json!({"do": "backup-read"})), LINE_MAX)?;
        let bytes = p["bytes_b64"].as_str().and_then(b64_decode).ok_or("an odd piece of the backup")?;
        if bytes.len() as u64 > PIECE || (bytes.is_empty() && p["end"] != true) {
            return Err("an odd piece of the backup".into());
        }
        offset += bytes.len() as u64;
        if offset > COPY_MAX {
            return Err("the backup is too large to take out".into());
        }
        f.write_all(&bytes).map_err(|e| e.to_string())?;
        if p["end"] == true {
            break offset;
        }
    };
    f.sync_all().map_err(|e| e.to_string())?;
    fs::rename(&part, dir.join(ASLEEP_COPY)).map_err(|e| e.to_string())?;
    let meta = json!({"save": save, "at": newest["at"].as_u64().unwrap_or(0), "bytes": copied, "files": newest["files"], "copy": true});
    host::replace_file(&dir.join(ASLEEP_META), meta.to_string().as_bytes(), host::own_uid(), 0o600)
}

/// The copy taken out when the server went to sleep, if there is one
fn asleep_meta(c: &Config, id: &str) -> Option<Value> {
    serde_json::from_slice(&fs::read(host::dirs(c, id).disks.join(ASLEEP_META)).ok()?).ok()
}

fn asleep_piece(c: &Config, id: &str, save: u64, offset: u64) -> Result<Value, String> {
    let meta = asleep_meta(c, id).filter(|m| m["save"] == save).ok_or("that backup is in the server: start it to read it")?;
    let path = host::dirs(c, id).disks.join(ASLEEP_COPY);
    let mut f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path).map_err(|e| e.to_string())?;
    let total = f.metadata().map_err(|e| e.to_string())?.len();
    if total != meta["bytes"].as_u64().unwrap_or(0) || offset > total {
        return Err("the copy is not whole".into());
    }
    f.seek(std::io::SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    let mut piece = Vec::new();
    f.take(PIECE).read_to_end(&mut piece).map_err(|e| e.to_string())?;
    let end = offset + piece.len() as u64 >= total;
    Ok(json!({"save": save, "offset": offset, "total": total, "bytes_b64": qmp::b64(&piece), "end": end}))
}

/// A running server's runner told its spec, when it says it has none
fn give_spec(c: &Config, r: &Record, catalogue: &Catalogue) -> Result<(), String> {
    let Some(k) = kept(c, &r.settings.id)? else { return Ok(()) };
    let spec = spec::spec(catalogue, &k, memory_mib(r))?;
    ask(c, r, &json!({"do": "spec", "spec": spec}), STATUS_WAIT, STATUS_CAP).map(|_| ())
}

/// Copied out, then off, marked asleep
fn put_to_sleep(host: &Mutex<Host>, c: &Config, r: &Record) {
    let id = r.settings.id.clone();
    if let Err(e) = copy_out(c, r) {
        eprintln!("game server {id}: its newest backup stays in the VM: {e}");
    }
    let slept = host::work_as(host, Some("asleep"), |h| {
        let still = h.state.computers.get(&id).is_some_and(|r| r.running && !r.asleep && r.trashed.is_none());
        if !still {
            return Err("no longer running".into());
        }
        let mut job = h.begin(Order::Stop { id: id.clone() })?;
        job.sleep = true;
        Ok(job)
    });
    if let Err(e) = slept {
        eprintln!("game server {id}: not put to sleep: {e}");
    }
}

/// One look at each running game server: a spec to those waiting for one,
/// sleep for those whose game auto-stop stopped
pub fn look(host: &Arc<Mutex<Host>>, games: &Arc<Games>) {
    let (c, list) = {
        let h = host::lock(host);
        let list: Vec<Record> = h
            .state
            .computers
            .values()
            .filter(|r| r.settings.os == Os::Games && r.running && !r.asleep && r.trashed.is_none() && !h.is_busy(&r.settings.id))
            .cloned()
            .collect();
        (h.config.clone(), list)
    };
    for r in list {
        if !host::running(&c, &r.settings.id) {
            continue;
        }
        let Some(held) = games.channels.take(&r.settings.id, Duration::ZERO) else { continue };
        // a runner not up yet (the VM boots) is looked at next time
        let Ok(st) = ask(&c, &r, &json!({"do": "status"}), STATUS_WAIT, STATUS_CAP) else { continue };
        if st["spec"] == false {
            if let Err(e) = give_spec(&c, &r, &games.catalogue) {
                eprintln!("game server {}: its spec: {e}", r.settings.id);
            }
        } else if st["asleep"] == true {
            let (host, c) = (host.clone(), c.clone());
            std::thread::spawn(move || {
                let _held = held;
                put_to_sleep(&host, &c, &r);
            });
        }
    }
}

pub fn watch(host: Arc<Mutex<Host>>, games: Arc<Games>) {
    loop {
        look(&host, &games);
        std::thread::sleep(WATCH_EVERY);
    }
}

/// `wake.sock`: `{"node":"name.owner"}` starts the game server carrying
/// that node if, and only if, it is asleep here; a wake while one is under
/// way is the same wake
pub fn wake(host: &Arc<Mutex<Host>>, games: &Arc<Games>, line: &str) -> Value {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Ask {
        node: String,
    }
    let r = serde_json::from_str::<Ask>(line).map_err(|e| format!("not an ask: {e}")).and_then(|a| {
        let id = {
            let h = host::lock(host);
            let r = server_of(&h.state, &a.node).ok_or("no game server by that node on this box")?;
            wakeable(r)?;
            r.settings.id.clone()
        };
        let Some(held) = games.waking.take(&id, Duration::ZERO) else { return Ok(json!({"waking": true})) };
        let host = host.clone();
        std::thread::spawn(move || {
            let _held = held;
            let woke = host::work_as(&host, Some("woke"), |h| {
                h.state.computers.get(&id).ok_or("gone".to_string()).and_then(wakeable)?;
                h.begin(Order::Start { id: id.clone() })
            });
            if let Err(e) = woke {
                eprintln!("game server {id}: not woken: {e}");
            }
        });
        Ok(json!({"waking": true}))
    });
    match r {
        Ok(v) => json!({"ok": v}),
        Err(e) => json!({"error": e}),
    }
}

/// What the box itself does for a server, beside its runner's requests
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Verb {
    Configure { settings: Settings },
    Settings,
    Backups,
    BackupGet { save: u64, offset: u64 },
    BackupPut { offset: u64, bytes_b64: String, end: bool },
}

/// One ask on `game.sock`: `{"node":"name.owner","req":<runner request>}`
/// or `{"node":"name.owner","box":<verb>}`
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub node: String,
    #[serde(default)]
    pub req: Option<Value>,
    #[serde(default, rename = "box")]
    pub verb: Option<Verb>,
}

pub fn parse(line: &str) -> Result<Ask, String> {
    let a: Ask = serde_json::from_str(line).map_err(|e| format!("not an ask: {e}"))?;
    if a.node.is_empty() || a.node.len() > 253 {
        return Err("a node is name.owner".into());
    }
    match (&a.req, &a.verb) {
        (Some(r), None) if !r.is_object() || !r["do"].is_string() => Err("a runner request is an object with its \"do\"".into()),
        (Some(r), None) if r["do"] == "spec" => Err("only the box gives a server its spec".into()),
        (Some(_), None) | (None, Some(_)) => Ok(a),
        _ => Err("an ask is a runner's request or the box's verb".into()),
    }
}

/// One ask on `game.sock`, answered
pub fn game(host: &Mutex<Host>, games: &Games, line: &str) -> Value {
    let r = parse(line).and_then(|a| {
        let (c, r, busy) = {
            let h = host::lock(host);
            let r = server_of(&h.state, &a.node).filter(|r| r.trashed.is_none()).cloned().ok_or("no game server by that node on this box")?;
            let busy = h.is_busy(&r.settings.id);
            (h.config.clone(), r, busy)
        };
        let id = r.settings.id.clone();
        let _held = games.channels.take(&id, QUEUE_WAIT).ok_or("the server is busy")?;
        let up = !busy && host::running(&c, &id);
        match (a.verb, a.req) {
            (Some(Verb::Configure { settings }), _) => {
                let old = kept(&c, &id)?;
                let k = spec::configure(&games.catalogue, old.as_ref(), settings, &mut random)?;
                keep(&c, &id, &k)?;
                spec::shown(&games.catalogue, &k)
            }
            (Some(Verb::Settings), _) => spec::shown(&games.catalogue, &kept(&c, &id)?.ok_or("no settings yet")?),
            (Some(Verb::Backups), _) if up => ask(&c, &r, &json!({"do": "backups"}), STATUS_WAIT, LINE_MAX),
            (Some(Verb::Backups), _) => Ok(json!({"backups": asleep_meta(&c, &id).into_iter().collect::<Vec<_>>()})),
            (Some(Verb::BackupGet { save, offset }), _) if up => {
                let req = json!({"do": "backup-read", "save": save, "offset": offset});
                ask(&c, &r, &req, deadline(&req), LINE_MAX)
            }
            (Some(Verb::BackupGet { save, offset }), _) => asleep_piece(&c, &id, save, offset),
            (Some(Verb::BackupPut { offset, bytes_b64, end }), _) if up => {
                let req = json!({"do": "backup-write", "offset": offset, "bytes_b64": bytes_b64, "end": end});
                ask(&c, &r, &req, deadline(&req), LINE_MAX)
            }
            (Some(Verb::BackupPut { .. }), _) => Err("start the server to put a backup back".into()),
            (None, Some(req)) if up => {
                let mut v = ask(&c, &r, &req, deadline(&req), LINE_MAX)?;
                if req["do"] == "status" {
                    v["vm"] = json!(true);
                    if v["spec"] == false && kept(&c, &id)?.is_none() {
                        v["waiting"] = json!("no settings yet");
                    }
                }
                Ok(v)
            }
            (None, Some(req)) if req["do"] == "status" => {
                Ok(json!({"vm": false, "spec": false, "status": null, "want_running": r.running, "asleep": r.asleep, "busy": busy}))
            }
            (None, Some(_)) if busy => Err("the server is busy with an order".into()),
            (None, Some(_)) => Err(if r.asleep { "the server is asleep" } else { "the server is not running" }.into()),
            (None, None) => Err("nothing asked".into()),
        }
    });
    match r {
        Ok(v) => json!({"ok": v}),
        Err(e) => json!({"error": e}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computer::{Computer, Nic, Where, GIB};

    fn record(id: &str, os: Os, node: &str) -> Record {
        let settings = Computer {
            id: id.into(),
            name: "craft".into(),
            os,
            cpu_millis: 2000,
            memory: 4 * GIB,
            root_bytes: 8 * GIB,
            home_bytes: GIB,
            place: Where::Any,
            nested: false,
            networks: vec![Nic { network: "ab".repeat(32), node: node.into() }, Nic { network: "cd".repeat(32), node: node.into() }],
        };
        Record {
            settings,
            user: "dana".into(),
            ssh_keys: vec![],
            uid: 62500,
            generation: 1,
            backing: "/x".into(),
            running: true,
            saves: 0,
            trashed: None,
            events: vec![],
            asleep: true,
        }
    }

    #[test]
    fn only_an_asleep_game_server_wakes() {
        let mut state = State::default();
        state.computers.insert("1111111111111111".into(), record("1111111111111111", Os::Games, "craft.dana"));
        state.computers.insert("2222222222222222".into(), record("2222222222222222", Os::Nixos, "dev.dana"));
        let r = server_of(&state, "craft.dana").unwrap();
        assert!(wakeable(r).is_ok());
        assert!(server_of(&state, "dev.dana").is_none(), "a computer is no game server");
        assert!(server_of(&state, "craft.eve").is_none());
        let stopped = Record { running: false, asleep: false, ..r.clone() };
        assert!(wakeable(&stopped).is_err(), "never one its owner stopped");
        let stopped_asleep = Record { running: false, ..r.clone() };
        assert!(wakeable(&stopped_asleep).is_err());
        assert!(wakeable(&Record { asleep: false, ..r.clone() }).is_err(), "a running one is not woken again");
        assert!(wakeable(&Record { trashed: Some(1), ..r.clone() }).is_err());
    }

    #[test]
    fn asleep_servers_keep_their_room_and_wait_for_a_player() {
        let dir = std::env::temp_dir().join(format!("compute-games-room-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg: Config = serde_json::from_value(json!({
            "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [100, 101],
            "state": dir.join("state"), "run": dir.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": "/i", "nested": false,
            "attach": "/a", "systemd_run": "/s", "systemctl": "/c", "mkfs_fat": "/m", "mcopy": "/mc",
            "cpu_millis": 3000, "memory": 5u64 << 30,
        }))
        .unwrap();
        let mut h = Host::open(cfg).unwrap();
        let asleep = record("1111111111111111", Os::Games, "craft.dana");
        let mut other = record("2222222222222222", Os::Nixos, "dev.dana");
        other.running = false;
        other.asleep = false;
        h.state.computers.insert(asleep.settings.id.clone(), asleep);
        h.state.computers.insert(other.settings.id.clone(), other);
        assert_eq!(h.wanted(), Vec::<String>::new(), "an asleep server is not started with the box");
        let e = h.begin(Order::Start { id: "2222222222222222".into() }).err().unwrap();
        assert!(e.contains("no room"), "the asleep one holds its room: {e}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_at_a_time_and_wakes_coalesce() {
        let set = Arc::new(OneAtATime::default());
        let first = set.take("a", Duration::ZERO).unwrap();
        assert!(set.take("a", Duration::ZERO).is_none(), "a second wake while one is under way is the same wake");
        assert!(set.take("b", Duration::ZERO).is_some(), "other servers are not held up");
        let waiter = {
            let set = set.clone();
            std::thread::spawn(move || set.take("a", Duration::from_secs(5)).is_some())
        };
        std::thread::sleep(Duration::from_millis(100));
        drop(first);
        assert!(waiter.join().unwrap(), "the next request goes once the first is done");
        let held = set.take("a", Duration::ZERO).unwrap();
        let t = Instant::now();
        assert!(set.take("a", Duration::from_millis(200)).is_none());
        assert!(t.elapsed() >= Duration::from_millis(200));
        drop(held);
    }

    #[test]
    fn the_answer_to_this_request_only() {
        let mut lines = vec![
            b"{\"id\":3,\"ok\":{\"stale\":true}}\n".to_vec(),
            b"not json\n".to_vec(),
            b"{\"id\":9,\"ok\":{\"status\":\"running\"}}\n".to_vec(),
        ]
        .into_iter();
        assert_eq!(pick(|| lines.next().ok_or("ended".to_string()), 9).unwrap(), json!({"status": "running"}));
        let mut err = vec![b"{\"id\":4,\"error\":\"no\\nsuch\"}\n".to_vec()].into_iter();
        assert_eq!(pick(|| err.next().ok_or("ended".to_string()), 4).unwrap_err(), "nosuch");
        assert!(pick(|| Ok(b"{\"id\":1}\n".to_vec()), 2).is_err(), "a runner that never answers this one runs out");
    }

    #[test]
    fn asks_are_checked() {
        assert!(parse(r#"{"node":"craft.dana","req":{"do":"status"}}"#).is_ok());
        assert!(parse(r#"{"node":"craft.dana","box":{"do":"backup-get","save":3,"offset":0}}"#).is_ok());
        assert!(parse(r#"{"node":"craft.dana","box":{"do":"configure","settings":{"game":{"catalogue":"minecraft"}}}}"#).is_ok());
        for bad in [
            r#"{"node":"craft.dana"}"#,
            r#"{"node":"craft.dana","req":{"do":"status"},"box":{"do":"settings"}}"#,
            r#"{"node":"craft.dana","req":{"do":"spec","spec":{}}}"#,
            r#"{"node":"craft.dana","req":"status"}"#,
            r#"{"node":"","req":{"do":"status"}}"#,
            r#"{"node":"craft.dana","box":{"do":"rm"}}"#,
            r#"{"node":"craft.dana","box":{"do":"settings"},"extra":1}"#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn deadlines_and_the_games_memory() {
        assert_eq!(deadline(&json!({"do": "status"})), Duration::from_secs(30));
        assert_eq!(deadline(&json!({"do": "stop"})), Duration::from_secs(180));
        let r = record("1111111111111111", Os::Games, "craft.dana");
        assert_eq!(memory_mib(&r), 4096 - 512);
        let small = Record { settings: Computer { memory: GIB, ..r.settings.clone() }, ..r };
        assert_eq!(memory_mib(&small), 1024 - 256);
        assert_eq!(b64_decode(&qmp::b64(b"hello, world")).unwrap(), b"hello, world");
        assert!(b64_decode("a").is_none());
    }

    #[test]
    fn settings_kept_root_only_beside_its_disks() {
        let dir = std::env::temp_dir().join(format!("compute-games-kept-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cfg: Config = serde_json::from_value(json!({
            "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [100, 101],
            "state": dir.join("state"), "run": dir.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": "/i", "nested": false,
            "attach": "/a", "systemd_run": "/s", "systemctl": "/c", "mkfs_fat": "/m", "mcopy": "/mc",
            "cpu_millis": 3000, "memory": 5u64 << 30,
        }))
        .unwrap();
        let id = "1111111111111111";
        fs::create_dir_all(host::dirs(&cfg, id).disks).unwrap();
        assert_eq!(kept(&cfg, id).unwrap(), None, "no settings yet");
        let games = Games::default();
        let s: Settings = serde_json::from_value(json!({"game": {"catalogue": "minecraft"}, "backup_every_secs": 3600})).unwrap();
        let k = spec::configure(&games.catalogue, None, s, &mut random).unwrap();
        keep(&cfg, id, &k).unwrap();
        assert_eq!(kept(&cfg, id).unwrap(), Some(k.clone()));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(settings_path(&cfg, id)).unwrap().permissions().mode() & 0o777, 0o600);
        let r = record(id, Os::Games, "craft.dana");
        let spec = spec::spec(&games.catalogue, &kept(&cfg, id).unwrap().unwrap(), memory_mib(&r)).unwrap();
        assert_eq!((spec.backup_every_secs, spec.memory_mib), (3600, 3584));
        let _ = fs::remove_dir_all(&dir);
    }
}
