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
// - From a VM's start until its runner first answers, the box keeps what the
//   guest prints on its console, in memory and only the last of it. Until
//   then its status says for how long nothing was heard (`silent`), its
//   console is the guest's (`boot`), and nothing else is asked of it: no
//   game runs before its runner has its spec.
// - `wake.sock`: the network's word that a packet came for an asleep
//   server's node; it is started once, however many words come.
// - `game.sock`: the app's requests for a server, passed by the storage
//   service once it has decided who may ask what (commonty-storage-net).
// - What the box keeps of a server (its settings, the asleep copy) is
//   sealed (XChaCha20-Poly1305) under a key derived from the computer's own
//   disk key, opened only to make a spec or serve a piece.

use commonty_compute_box::attach;
use commonty_compute_box::computer::Os;
use commonty_compute_box::games::{forget_copy, ARRIVED, ASLEEP_COPY, ASLEEP_META, SETTINGS};
use commonty_compute_box::host::{self, Config, Host, Moving, Record, State};
use commonty_compute_box::now::Now;
use commonty_compute_box::order::Order;
use commonty_compute_box::qmp;
use commonty_games_core::catalogue::{Catalogue, Game};
use commonty_games_core::spec::{self, Kept, Settings};
use serde::Deserialize;
use sha2::Digest;
use serde_json::{json, Value};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::{Read, Seek, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// a request or an answer on game.sock, and an answer from a runner
pub const LINE_MAX: u64 = 8 << 20;
/// a piece of a backup, either way (the runner's own)
pub const PIECE: u64 = 4 << 20;
/// the asleep copy, at most
pub const COPY_MAX: u64 = 2 << 30;
/// how often each running server's status is read
pub const WATCH_EVERY: Duration = Duration::from_secs(5);
pub const OPEN_EVERY: Duration = Duration::from_secs(30);
const STATUS_WAIT: Duration = Duration::from_secs(5);
/// a server whose status keeps failing is looked at less often, up to this
const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// taking the asleep copy out takes this long at most
const COPY_TIME: Duration = Duration::from_secs(600);
/// asks waiting or under way on one server at once (one of each)
const PER_SERVER: usize = 2;
/// asks under way on the box at once
pub const AT_ONCE: usize = 8;
const STATUS_CAP: u64 = 64 << 10;
/// how long a request waits for the one before it on the same server
const QUEUE_WAIT: Duration = Duration::from_secs(20);
/// what a guest printed as it started, at most: lines, and bytes in each
const BOOT_LINES: usize = 500;
const BOOT_LINE: usize = 1000;
/// how long a guest that never answers is listened to
const BOOT_FOR: Duration = Duration::from_secs(3600);
/// what a server not up yet answers to anything asked of its game; the app
/// knows by it that there is nothing to save (app/games, NONE_RUNS)
pub const NOT_UP: &str = "the server has not come up yet";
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

/// The last lines a guest printed as it started, numbered from 0
#[derive(Default)]
struct Printed {
    lines: VecDeque<String>,
    next: u64,
}

impl Printed {
    fn add(&mut self, raw: &[u8]) {
        self.lines.push_back(plain(raw));
        self.next += 1;
        if self.lines.len() > BOOT_LINES {
            self.lines.pop_front();
        }
    }

    /// The lines from number `after` on, as the runner gives its console
    fn after(&self, after: u64) -> Value {
        let first = self.next - self.lines.len() as u64;
        let lines: Vec<Value> = self.lines.iter().zip(first..).filter(|(_, n)| *n >= after).map(|(l, n)| json!([n, l])).collect();
        json!({"lines": lines, "next": self.next, "boot": true})
    }
}

/// A console line as text and colours: every other escape and control
/// character is left out, and what is too long
fn plain(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let mut out = String::new();
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if out.len() >= BOOT_LINE {
            break;
        }
        if c == '\x1b' {
            if it.next_if_eq(&'[').is_none() {
                it.next();
                continue;
            }
            let mut args = String::new();
            while let Some(a) = it.next_if(|a| a.is_ascii_digit() || matches!(a, ';' | '?')) {
                args.push(a);
            }
            if it.next() == Some('m') && args.len() <= 20 && !args.contains('?') {
                out.push_str(&format!("\x1b[{args}m"));
            }
        } else if !c.is_control() || c == '\t' {
            out.push(c);
        }
    }
    out
}

/// A VM from its start: which one it is (its QEMU makes its sockets anew),
/// and, until its runner answers, what its guest prints
struct Boot {
    vm: (u64, i64, i64),
    since: Instant,
    answered: bool,
    printed: Arc<Mutex<Printed>>,
    listening: Option<qmp::Ends>,
}

pub struct Games {
    pub catalogue: Catalogue,
    pub channels: Arc<OneAtATime>,
    pub waking: Arc<OneAtATime>,
    // asks per server, waiting or under way; and on the whole box
    queued: Arc<Mutex<BTreeMap<String, usize>>>,
    running: Arc<Mutex<usize>>,
    // servers whose status failed: how many times, and when to look again
    failing: Mutex<BTreeMap<String, (u32, Instant)>>,
    // why a server's last rebuild failed, until the next one or a restart of
    // this service
    not_rebuilt: Mutex<BTreeMap<String, String>>,
    boots: Mutex<BTreeMap<String, Boot>>,
    // when this service started: of a VM older than it, it can't say
    // whether the runner ever answered
    born: i64,
    /// the CPU readings and last answers `Verb::Now` is told from
    pub now: Now,
}

impl Default for Games {
    fn default() -> Self {
        Games {
            catalogue: commonty_games_core::catalogue::bundled(),
            channels: Default::default(),
            waking: Default::default(),
            queued: Default::default(),
            running: Default::default(),
            failing: Default::default(),
            not_rebuilt: Default::default(),
            boots: Default::default(),
            born: host::now() as i64,
            now: Now::default(),
        }
    }
}

/// A place counted while held, given back on drop
pub struct Counted<F: FnMut()>(F);

impl<F: FnMut()> Drop for Counted<F> {
    fn drop(&mut self) {
        (self.0)()
    }
}

impl Games {
    /// A place in a server's queue: one under way and one waiting, no more
    pub fn queue(&self, id: &str) -> Option<Counted<impl FnMut()>> {
        let mut q = self.queued.lock().unwrap_or_else(|p| p.into_inner());
        let n = q.entry(id.to_string()).or_default();
        if *n >= PER_SERVER {
            return None;
        }
        *n += 1;
        let (queued, id) = (self.queued.clone(), id.to_string());
        Some(Counted(move || {
            let mut q = queued.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(n) = q.get_mut(&id) {
                *n -= 1;
                if *n == 0 {
                    q.remove(&id);
                }
            }
        }))
    }

    /// A place among the asks under way on the box
    pub fn slot(&self) -> Option<Counted<impl FnMut()>> {
        let mut n = self.running.lock().unwrap_or_else(|p| p.into_inner());
        if *n >= AT_ONCE {
            return None;
        }
        *n += 1;
        let running = self.running.clone();
        Some(Counted(move || *running.lock().unwrap_or_else(|p| p.into_inner()) -= 1))
    }

    /// What an ask on a server holds, in this order: its place in the
    /// server's queue, the server's channel (waiting up to `wait`), then a
    /// place on the box, so one server's asks never take more than one
    #[allow(clippy::type_complexity)] // three guards, dropped in reverse order
    pub fn places(&self, id: &str, wait: Duration) -> Result<(Counted<impl FnMut()>, Held, Counted<impl FnMut()>), String> {
        let queued = self.queue(id).ok_or("the server is busy")?;
        let held = self.channels.take(id, wait).ok_or("the server is busy")?;
        let slot = self.slot().ok_or("the box is busy")?;
        Ok((queued, held, slot))
    }

    /// A rebuild's end, or its beginning (`None`)
    fn rebuilt(&self, id: &str, failed: Option<&str>) {
        let mut n = self.not_rebuilt.lock().unwrap_or_else(|p| p.into_inner());
        match failed {
            Some(why) => n.insert(id.into(), why.into()),
            None => n.remove(id),
        };
    }

    fn not_rebuilt(&self, id: &str) -> Option<String> {
        self.not_rebuilt.lock().unwrap_or_else(|p| p.into_inner()).get(id).cloned()
    }

    /// A VM that runs, by its sockets: a new one is waited for, unless it is
    /// older than this service. True when it is new
    fn runs(&self, id: &str, vm: (u64, i64, i64), now: Instant) -> bool {
        let mut b = self.boots.lock().unwrap_or_else(|p| p.into_inner());
        if b.get(id).is_some_and(|b| b.vm == vm) {
            return false;
        }
        let answered = vm.1 <= self.born;
        b.insert(id.into(), Boot { vm, since: now, answered, printed: Default::default(), listening: None });
        // it is looked at at once, however long the one before it failed
        self.failing.lock().unwrap_or_else(|p| p.into_inner()).remove(id);
        !answered
    }

    /// Its runner answered: its console is its game's from now on
    fn answered(&self, id: &str) {
        if let Some(b) = self.boots.lock().unwrap_or_else(|p| p.into_inner()).get_mut(id) {
            b.answered = true;
            b.listening = None;
            b.printed = Default::default();
        }
    }

    /// For how long nothing was heard of a server since its VM started, and
    /// what its guest printed; None once its runner has answered
    fn silent(&self, id: &str, now: Instant) -> Option<(Duration, Arc<Mutex<Printed>>)> {
        let b = self.boots.lock().unwrap_or_else(|p| p.into_inner());
        b.get(id).filter(|b| !b.answered).map(|b| (now.saturating_duration_since(b.since), b.printed.clone()))
    }

    /// Whether a server's status is due a look now
    fn due(&self, id: &str, now: Instant) -> bool {
        self.failing.lock().unwrap_or_else(|p| p.into_inner()).get(id).is_none_or(|(_, at)| now >= *at)
    }

    /// A look that worked, or one that failed: each failure waits twice as
    /// long as the last before the next, up to a minute
    fn looked(&self, id: &str, ok: bool, now: Instant) {
        let mut f = self.failing.lock().unwrap_or_else(|p| p.into_inner());
        if ok {
            f.remove(id);
            return;
        }
        let n = f.get(id).map_or(1, |(n, _)| n.saturating_add(1));
        let wait = (WATCH_EVERY * 2u32.saturating_pow(n.min(8) - 1)).min(BACKOFF_MAX);
        f.insert(id.to_string(), (n, now + wait));
    }
}

/// Each VM's start noticed, and a new one's console listened to. One passed
/// over while an order is under way stays the VM it was
fn boots(c: &Config, games: &Arc<Games>, list: &[Record]) {
    for r in list {
        let (id, d) = (&r.settings.id, host::dirs(c, &r.settings.id));
        let Ok(m) = fs::symlink_metadata(d.game()) else { continue };
        if !games.runs(id, (m.ino(), m.mtime(), m.mtime_nsec()), Instant::now()) {
            continue;
        }
        let Ok(mut line) = qmp::pipe(&d.console(), r.uid, BOOT_FOR) else { continue };
        let printed = {
            let mut b = games.boots.lock().unwrap_or_else(|p| p.into_inner());
            let Some(b) = b.get_mut(id) else { continue };
            b.listening = Some(line.ends());
            b.printed.clone()
        };
        std::thread::spawn(move || {
            while let Ok(l) = line.read_capped(STATUS_CAP) {
                printed.lock().unwrap_or_else(|p| p.into_inner()).add(&l);
            }
        });
    }
}

/// The key the box seals a server's files with: from the computer's own
/// disk key (state/keys/<id>), never kept
fn sealing_key(c: &Config, id: &str) -> Result<[u8; 32], String> {
    let text = fs::read_to_string(c.state.join("keys").join(id)).map_err(|e| format!("the computer's key: {e}"))?;
    let raw: [u8; 32] = hex::decode(text.trim()).ok().and_then(|b| b.try_into().ok()).ok_or("the computer's key is not a key")?;
    let mut out = [0u8; 32];
    hkdf::Hkdf::<sha2::Sha256>::new(None, &raw).expand(b"commonty game server files v1", &mut out).map_err(|_| "a key".to_string())?;
    Ok(out)
}

/// `plain` sealed: a random nonce, then the ciphertext and its tag; `aad`
/// binds it to its place (which server, which file, which piece)
pub fn seal(key: &[u8; 32], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let mut nonce = [0u8; 24];
    random(&mut nonce);
    let ct = XChaCha20Poly1305::new(key.into()).encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad }).expect("sealing in memory");
    [&nonce[..], &ct].concat()
}

pub fn open(key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, String> {
    if sealed.len() < 24 + 16 {
        return Err("a sealed file cut short".into());
    }
    XChaCha20Poly1305::new(key.into())
        .decrypt(XNonce::from_slice(&sealed[..24]), Payload { msg: &sealed[24..], aad })
        .map_err(|_| "a sealed file that does not open".to_string())
}

/// The asleep copy's pieces, each sealed alone: where piece `i` starts
fn sealed_at(i: u64) -> u64 {
    i * (24 + PIECE + 16)
}

fn piece_aad(id: &str, save: u64, i: u64, last: bool) -> Vec<u8> {
    format!("commonty asleep copy\0{id}\0{save}\0{i}\0{last}").into_bytes()
}

/// Which game a server runs, for whoever may see its status: the
/// catalogue's id, `custom` for the owner's own egg, null before settings
pub fn game_of(k: Option<&Kept>) -> Value {
    match k.map(|k| &k.settings.game) {
        Some(spec::Choice::Catalogue(id)) => json!(id),
        Some(spec::Choice::Custom(_)) => json!("custom"),
        None => Value::Null,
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
        Some("mod-install" | "mod-write") => 120,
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
        Ok(b) => {
            let plain = open(&sealing_key(c, id)?, format!("{SETTINGS}\0{id}").as_bytes(), &b)?;
            serde_json::from_slice(&plain).map(Some).map_err(|e| format!("{SETTINGS}: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn keep(c: &Config, id: &str, k: &Kept) -> Result<(), String> {
    let bytes = serde_json::to_vec(k).map_err(|e| e.to_string())?;
    let sealed = seal(&sealing_key(c, id)?, format!("{SETTINGS}\0{id}").as_bytes(), &bytes);
    host::replace_file(&settings_path(c, id), &sealed, host::own_uid(), 0o600)
}

fn number_path(c: &Config, id: &str) -> PathBuf {
    host::dirs(c, id).disks.join("game-number")
}

// the number of the form these settings came by; beside them, not in them, so
// that a box gone back a release still reads its servers' settings
fn kept_number(c: &Config, id: &str) -> Result<Option<u64>, String> {
    match fs::read_to_string(number_path(c, id)) {
        Ok(n) => n.trim().parse().map(Some).map_err(|_| "a damaged settings number".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// The number to keep with a form given as `given`, or why it is not taken:
/// an older one than the server has. The same one again is (a repeat)
fn newer(kept: Option<u64>, given: Option<u64>) -> Result<u64, String> {
    let kept = kept.unwrap_or(0);
    match given {
        None => Ok(kept.saturating_add(1)),
        Some(n) if n >= kept => Ok(n),
        Some(_) => Err("newer settings are there already".into()),
    }
}

fn numbered(mut shown: Value, n: u64) -> Result<Value, String> {
    shown["number"] = json!(n);
    Ok(shown)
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
    if req["do"] == "say" {
        // here too: a server's runner may be older than its box
        let k = kept(c, &r.settings.id)?;
        let all = commonty_games_core::catalogue::bundled();
        let say = k.as_ref().and_then(|k| spec::game_of(&all, &k.settings.game).ok()).and_then(|g| g.commands.say.as_deref());
        if let (Some(say), Some(text)) = (say, req["text"].as_str()) {
            req["text"] = json!(commonty_games_core::catalogue::sayable(say, text));
        }
    }
    let id = (host::now() << 20) | (NEXT.fetch_add(1, Ordering::Relaxed) & 0xfffff);
    req.as_object_mut().ok_or("a runner request is an object")?.insert("id".into(), json!(id));
    let mut line = qmp::pipe(&host::dirs(c, &r.settings.id).game(), r.uid, limit)?;
    line.send_line(req.to_string().as_bytes())?;
    pick(|| line.read_capped(cap), id)
}

/// The runner's backups without the empty ones, which a runner of before
/// called complete; `failed` says why the last one was not made
fn with_worlds(list: &Value) -> Value {
    let all = list["backups"].as_array().cloned().unwrap_or_default();
    let empty = |b: &Value| b["files"] == 0;
    let failed = match all.last() {
        Some(b) if empty(b) => json!("no world found"),
        _ => list["failed"].clone(),
    };
    let mut out = json!({"backups": all.into_iter().filter(|b| !empty(b)).collect::<Vec<_>>(), "failed": failed});
    // why a roll back did not last
    if list["moved_back"].is_string() {
        out["moved_back"] = list["moved_back"].clone();
    }
    out
}

/// Whether save `n` is one of the empty ones: put back, it would only take
/// the world away
fn is_empty_save(list: &Value, n: &Value) -> bool {
    list["backups"].as_array().is_some_and(|l| l.iter().any(|b| b["save"] == *n && b["files"] == 0))
}

/// A runner's request, answered; none by which a world would be lost, or a
/// backup without one called good, whatever runner the server has
fn with_a_world(req: &Value, plays: impl FnOnce() -> Result<Option<String>, String>, mut ask: impl FnMut(&Value) -> Result<Value, String>) -> Result<Value, String> {
    if req["do"] == "rollback" || req["do"] == "restore" {
        let list = ask(&json!({"do": "backups"}))?;
        if is_empty_save(&list, &req["save"]) {
            return Err("that backup has no world in it".into());
        }
        // a runner of before does not look, nor say so in its list, and
        // plays the world of the name it was given, there or not
        if let Some(world) = if list.get("failed").is_none() { plays()? } else { None } {
            if !names_in(&world, &req["save"], &mut ask)? {
                return Err("that backup does not hold the world this server plays; a new server of the game can take it".into());
            }
        }
    }
    let v = ask(req)?;
    if req["do"] == "save" && v["files"] == 0 {
        return Err("no world found".into());
    }
    Ok(v)
}

/// Whether save `n`'s archive names a file in `folder`: its first file is in
/// its first piece, and the list of them all is at its end
fn names_in(folder: &str, n: &Value, ask: &mut impl FnMut(&Value) -> Result<Value, String>) -> Result<bool, String> {
    let mut piece = |offset: u64| -> Result<(bool, u64), String> {
        let p = ask(&json!({"do": "backup-read", "save": n, "offset": offset}))?;
        let bytes = p["bytes_b64"].as_str().and_then(qmp::b64_decode).ok_or("a piece of the backup did not read")?;
        let here = bytes.windows(folder.len()).any(|w| w == folder.as_bytes());
        Ok((here, p["total"].as_u64().ok_or("the backup's size was not said")?))
    };
    let (here, total) = piece(0)?;
    if here || total <= PIECE {
        return Ok(here);
    }
    Ok(piece(total - PIECE)?.0)
}

/// The newest backup copied out of the VM into its state directory, a piece
/// at a time, each sealed, before the VM goes off: within COPY_TIME and
/// COPY_MAX, every piece but the last exactly PIECE bytes. A copy not
/// finished leaves nothing behind
fn copy_out(c: &Config, r: &Record) -> Result<(), String> {
    let until = Instant::now() + COPY_TIME;
    let id = &r.settings.id;
    let list = with_worlds(&ask(c, r, &json!({"do": "backups"}), STATUS_WAIT, LINE_MAX)?);
    let took = list["backups"].as_array().and_then(|b| b.last()).ok_or("no backup to take out".to_string()).and_then(|newest| {
        let key = sealing_key(c, id)?;
        take_out(&key, id, newest, &host::dirs(c, id).disks, until, |req, limit| ask(c, r, req, limit, LINE_MAX))
    });
    keep_failed(&host::dirs(c, id).disks, &list["failed"])?;
    took
}

/// Why the last backup failed, kept beside the copy while the server sleeps
fn keep_failed(dir: &std::path::Path, failed: &Value) -> Result<(), String> {
    let path = dir.join(ASLEEP_META);
    // one that does not read is not written over: it says which copy is here
    let mut meta: Value = match fs::read(&path) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("the copy's record: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(format!("the copy's record: {e}")),
    };
    if !meta.is_object() {
        return Err("the copy's record is not one".into());
    }
    if meta["failed"] == *failed {
        return Ok(());
    }
    meta["failed"] = failed.clone();
    host::replace_file(&path, meta.to_string().as_bytes(), host::own_uid(), 0o600)
}

/// What a sleeping server's backups are: the copy, if there is one with a
/// world in it
fn asleep_backups(meta: Option<Value>) -> Value {
    let mut meta = meta.unwrap_or(json!({}));
    let failed = meta.as_object_mut().and_then(|m| m.remove("failed")).unwrap_or(Value::Null);
    with_worlds(&json!({"backups": if meta["save"].is_u64() { vec![meta] } else { vec![] }, "failed": failed}))
}

/// The world as it is once its game has stopped, copied out before the VM
/// goes off (compute's `TakeFn`): at an owner's stop, and for a move. A
/// runner that does not answer costs a stop a few seconds, a move, which
/// may have started the VM for this, all of `within`
pub fn take_world(catalogue: &Catalogue, c: &Config, r: &Record, within: Duration) -> Result<(), String> {
    let until = Instant::now() + within;
    let spec = |r: &Record| give_spec(c, r, catalogue);
    let took = world_out(c, r, until, spec, |req, limit| ask(c, r, req, limit, LINE_MAX), std::thread::sleep);
    took.map_err(|e| if e.contains("too large") { "its world and its mods are larger than 2 GB, the most that is taken out whole".into() } else { e })
}

/// `take_world` through `fetch`, a request and how long it may take
fn world_out(
    c: &Config,
    r: &Record,
    until: Instant,
    spec: impl Fn(&Record) -> Result<(), String>,
    mut fetch: impl FnMut(&Value, Duration) -> Result<Value, String>,
    sleep: impl Fn(Duration),
) -> Result<(), String> {
    let id = &r.settings.id;
    let dir = host::dirs(c, id).disks;
    forget_copy(&dir)?;
    let left = |most: Duration| until.checked_duration_since(Instant::now()).map(|l| l.min(most)).ok_or("its game did not stop in time".to_string());
    // a VM just started for this answers in a while; and a game still on its
    // way up is not stopped by a stop: a runner of before moves would go on
    // and start it
    let leaving = r.moving.is_some();
    loop {
        match fetch(&json!({"do": "status"}), left(STATUS_WAIT)?) {
            Ok(st) if st["spec"] == false => spec(r)?,
            Ok(st) if !matches!(st["status"]["status"].as_str(), Some("starting" | "installing" | "retrying")) => break,
            Ok(_) if !leaving => return Err("its game was not up yet".into()),
            Ok(_) => {}
            Err(e) if !leaving => return Err(e),
            Err(_) => {}
        }
        left(Duration::MAX)?;
        sleep(Duration::from_secs(2));
    }
    let stop = json!({"do": "stop"});
    let st = fetch(&stop, left(deadline(&stop))?)?;
    if st["status"]["status"] != "stopped" {
        return Err("its game did not stop".into());
    }
    // the stop saves before the game ends, and the game writes as it ends
    let save = json!({"do": "save"});
    let saved = fetch(&save, left(deadline(&save))?)?;
    // a runner of before makes a backup of nothing too
    if saved["files"] == 0 {
        return Err("no world found".into());
    }
    let n = saved["save"].as_u64().ok_or("no backup to take out")?;
    let list = fetch(&json!({"do": "backups"}), left(STATUS_WAIT)?)?;
    let mut newest = list["backups"].as_array().and_then(|b| b.iter().find(|b| b["save"] == n)).cloned().ok_or("no backup to take out")?;
    if leaving && newest["without_mods"] == true {
        return Err("its world with its mods is too large to take out".into());
    }
    newest["final"] = json!(true);
    take_out(&sealing_key(c, id)?, id, &newest, &dir, until, fetch)
}

/// Noted for the arrival's order: the runner read the whole world back. The
/// server is on this box for good only once the controller says so
fn note_arrived(c: &Config, r: &Record, st: &Value) {
    let path = host::dirs(c, &r.settings.id).disks.join(ARRIVED);
    if r.moving == Some(Moving::Arriving) && st["arrival"] == "whole" && !path.exists() {
        if let Err(e) = host::replace_file(&path, b"{}", host::own_uid(), 0o600) {
            eprintln!("game server {}: its arrival not noted: {e}", r.settings.id);
        }
    }
}

/// The copy of `newest` taken into `dir` through `fetch` (a request and how
/// long it may take): by `until`, or nothing left behind
pub fn take_out(key: &[u8; 32], id: &str, newest: &Value, dir: &std::path::Path, until: Instant, fetch: impl FnMut(&Value, Duration) -> Result<Value, String>) -> Result<(), String> {
    let part = dir.join(format!("{ASLEEP_COPY}.part"));
    let copied = copy_pieces(key, id, newest, dir, &part, until, fetch);
    if copied.is_err() {
        let _ = fs::remove_file(&part);
    }
    copied
}

/// A piece the runner gave, held to the copy's rules: the total the same
/// each time and within COPY_MAX, every piece but the last exactly PIECE;
/// its bytes, and whether it is the last
pub fn check_piece(p: &Value, offset: u64, total: &mut Option<u64>) -> Result<(Vec<u8>, bool), String> {
    let t = p["total"].as_u64().ok_or("an odd piece of the backup")?;
    if t > COPY_MAX {
        return Err("the backup is too large to take out".into());
    }
    if *total.get_or_insert(t) != t {
        return Err("the backup changed while it was taken out".into());
    }
    let bytes = p["bytes_b64"].as_str().and_then(qmp::b64_decode).ok_or("an odd piece of the backup")?;
    let last = offset + bytes.len() as u64 == t;
    if p["end"] != json!(last) || bytes.len() as u64 > PIECE || (!last && bytes.len() as u64 != PIECE) {
        return Err("an odd piece of the backup".into());
    }
    Ok((bytes, last))
}

/// A running server's status as the box tells it: the runner's (the guest's,
/// so anything), which must be an object
pub fn told(mut v: Value, waiting: bool) -> Result<Value, String> {
    let o = v.as_object_mut().ok_or("the runner's status is not one")?;
    o.insert("vm".into(), json!(true));
    if waiting {
        o.insert("waiting".into(), json!("no settings yet"));
    }
    Ok(v)
}

fn copy_pieces(
    key: &[u8; 32],
    id: &str,
    newest: &Value,
    dir: &std::path::Path,
    part: &std::path::Path,
    until: Instant,
    mut fetch: impl FnMut(&Value, Duration) -> Result<Value, String>,
) -> Result<(), String> {
    let save = newest["save"].as_u64().ok_or("an odd backup")?;
    let _ = fs::remove_file(part);
    host::create_file(part, b"", host::own_uid(), 0o600)?;
    let mut f = fs::OpenOptions::new().append(true).custom_flags(libc::O_NOFOLLOW).open(part).map_err(|e| e.to_string())?;
    let mut offset = 0u64;
    let mut total = None;
    let mut sum = sha2::Sha256::new();
    for i in 0..=COPY_MAX / PIECE {
        let left = until.checked_duration_since(Instant::now()).ok_or("taking the backup out took too long")?;
        let req = json!({"do": "backup-read", "save": save, "offset": offset});
        let p = fetch(&req, deadline(&req).min(left))?;
        let (bytes, last) = check_piece(&p, offset, &mut total)?;
        f.write_all(&seal(key, &piece_aad(id, save, i, last), &bytes)).map_err(|e| e.to_string())?;
        sum.update(&bytes);
        offset += bytes.len() as u64;
        if last {
            f.sync_all().map_err(|e| e.to_string())?;
            fs::rename(part, dir.join(ASLEEP_COPY)).map_err(|e| e.to_string())?;
            let mut meta = json!({"save": save, "at": newest["at"].as_u64().unwrap_or(0), "bytes": offset, "files": newest["files"].as_u64(), "copy": true,
                "final": newest["final"] == true, "sha256": hex::encode(sum.finalize())});
            if newest["without_mods"] == true {
                meta["without_mods"] = json!(true);
            }
            return host::replace_file(&dir.join(ASLEEP_META), meta.to_string().as_bytes(), host::own_uid(), 0o600);
        }
    }
    Err("the backup has too many pieces".into())
}

/// The copy taken out when the server went to sleep, if there is one
fn asleep_meta(c: &Config, id: &str) -> Option<Value> {
    serde_json::from_slice(&fs::read(host::dirs(c, id).disks.join(ASLEEP_META)).ok()?).ok()
}

fn asleep_piece(c: &Config, id: &str, save: u64, offset: u64) -> Result<Value, String> {
    let meta = asleep_meta(c, id).filter(|m| m["save"] == save).ok_or("that backup is in the server: start it to read it")?;
    let total = meta["bytes"].as_u64().ok_or("the copy is not whole")?;
    if offset % PIECE != 0 || offset > total || (offset == total && total != 0) {
        return Err("read a backup a piece at a time".into());
    }
    let i = offset / PIECE;
    let len = (total - offset).min(PIECE);
    let last = offset + len == total;
    let path = host::dirs(c, id).disks.join(ASLEEP_COPY);
    let mut f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path).map_err(|e| e.to_string())?;
    f.seek(std::io::SeekFrom::Start(sealed_at(i))).map_err(|e| e.to_string())?;
    let mut sealed = vec![0u8; (24 + len + 16) as usize];
    f.read_exact(&mut sealed).map_err(|_| "the copy is not whole".to_string())?;
    let piece = open(&sealing_key(c, id)?, &piece_aad(id, save, i, last), &sealed)?;
    Ok(json!({"save": save, "offset": offset, "total": total, "bytes_b64": qmp::b64(&piece), "end": last}))
}

/// A running server's runner told its spec, when it says it has none
// the ports the running game's guests reach, as its spec had them: settings
// saved since count from the next start, like the rest of them
fn ports_path(c: &Config, id: &str) -> PathBuf {
    host::dirs(c, id).disks.join("game-ports")
}

type Ports = (Vec<u16>, Vec<u16>);

fn ports_given(c: &Config, id: &str, game: &Game, env: &commonty_games_core::settings::Env) -> Result<(), String> {
    let ports: Ports = if game.guests_closed(env).is_some() { Default::default() } else { game.open_ports() };
    host::replace_file(&ports_path(c, id), json!(ports).to_string().as_bytes(), host::own_uid(), 0o600)
}

/// TCP and UDP; None for a server with no settings yet
fn ports_now(c: &Config, id: &str, catalogue: &Catalogue) -> Result<Option<Ports>, String> {
    match fs::read(ports_path(c, id)) {
        Ok(b) => return serde_json::from_slice(&b).map(Some).map_err(|e| format!("game-ports: {e}")),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    // started before its ports were noted
    let Some(k) = kept(c, id)? else { return Ok(None) };
    let game = spec::game_of(catalogue, &k.settings.game)?;
    Ok(Some(if game.admin_where_players_join() { Default::default() } else { game.open_ports() }))
}

fn give_spec(c: &Config, r: &Record, catalogue: &Catalogue) -> Result<(), String> {
    let Some(k) = kept(c, &r.settings.id)? else { return Ok(()) };
    let mut spec = spec::spec(catalogue, &k, memory_mib(r))?;
    // no game runs in it while it waits for this
    ports_given(c, &r.settings.id, &spec.game, &spec.env)?;
    spec.purpose = match r.moving {
        None => spec::Purpose::Play,
        Some(Moving::Leaving) => spec::Purpose::Leave,
        Some(Moving::Arriving | Moving::Arrived) => spec::Purpose::Arrive,
    };
    ask(c, r, &json!({"do": "spec", "spec": spec}), STATUS_WAIT, STATUS_CAP).map(|_| ())
}

/// How long whoever is on has, once told their server stops
pub const WARN_TIME: Duration = Duration::from_secs(30);

/// Whoever is on a server about to stop told so. True if they were: with
/// nobody on, or a game that cannot list them or say a thing, there is nothing
/// to wait for
pub fn warn(c: &Config, r: &Record) -> bool {
    // asked while the box's order waits to be answered: briefly
    warn_through(|req, limit| ask(c, r, req, limit.min(WARN_ASK), LINE_MAX))
}

const WARN_ASK: Duration = Duration::from_secs(5);

fn warn_through(mut fetch: impl FnMut(&Value, Duration) -> Result<Value, String>) -> bool {
    let on = fetch(&json!({"do": "players"}), STATUS_WAIT).is_ok_and(|p| p["players"].as_array().is_some_and(|l| !l.is_empty()) || p["on"].as_u64().is_some_and(|n| n > 0));
    on && fetch(&json!({"do": "say", "text": "This server stops in 30 seconds. Get to a safe place."}), STATUS_WAIT).is_ok()
}

/// What a person's ask of the runner says of the game staying stopped over a
/// boot: a stop holds it, a start or a roll back lets it go
fn holds(verb: Option<&str>) -> Option<bool> {
    match verb {
        Some("stop") => Some(true),
        Some("start" | "rollback") => Some(false),
        _ => None,
    }
}

/// A person's ask of the runner, with the hold it sets or lets go: a stop
/// holds only once taken. A start or a roll back lets go before it is asked,
/// so that an answer lost on the way never has the game stopped again, and
/// holds as before where the runner says it still would not run it
fn asked(host: &Mutex<Host>, id: &str, req: &Value, mut ask: impl FnMut(&Value) -> Result<Value, String>) -> Result<Value, String> {
    let holds = holds(req["do"].as_str());
    let was = host::lock(host).state.computers.get(id).is_some_and(|r| r.held);
    if holds == Some(false) {
        host::lock(host).hold(id, false)?;
    }
    match ask(req) {
        Ok(v) => {
            if holds == Some(true) {
                host::lock(host).hold(id, true)?;
            }
            Ok(v)
        }
        Err(e) => {
            if holds == Some(false) && was && ask(&json!({"do": "status"})).is_ok_and(|s| s["want_running"] == false) {
                host::lock(host).hold(id, true)?;
            }
            Err(e)
        }
    }
}

/// The game held stopped, stopped again in a runner that would run it
fn keep_stopped(host: &Mutex<Host>, c: &Config, r: &Record) {
    let id = &r.settings.id;
    if !host::lock(host).state.computers.get(id).is_some_and(|r| r.held) {
        return;
    }
    let stop = json!({"do": "stop"});
    if let Err(e) = ask(c, r, &stop, deadline(&stop), STATUS_CAP) {
        eprintln!("game server {id}: not stopped again: {e}");
    }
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

/// One look at each running game server, each on its own thread so a slow
/// guest holds up only itself: a spec to those waiting for one, sleep for
/// those whose game auto-stop stopped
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
        games.boots.lock().unwrap_or_else(|p| p.into_inner()).retain(|id, _| h.state.computers.get(id).is_some_and(|r| r.running));
        (h.config.clone(), list)
    };
    boots(&c, games, &list);
    let (host, g) = (host.clone(), games.clone());
    each_alone(games, list, move |r, _held| {
        let id = r.settings.id.clone();
        if !host::running(&c, &id) {
            return;
        }
        // a runner not up yet (the VM boots) is looked at again later
        let st = ask(&c, &r, &json!({"do": "status"}), STATUS_WAIT, STATUS_CAP);
        g.looked(&id, st.is_ok(), Instant::now());
        let Ok(st) = st else { return };
        g.answered(&id);
        note_arrived(&c, &r, &st);
        if st["spec"] == false {
            // as it is now: an order since this look began may have made one
            // that arrived the server, and its spec says whether it plays
            let now = {
                let h = host::lock(&host);
                h.state.computers.get(&id).filter(|_| !h.is_busy(&id)).cloned()
            };
            let Some(r) = now else { return };
            match give_spec(&c, &r, &g.catalogue) {
                Ok(()) => keep_stopped(&host, &c, &r),
                Err(e) => eprintln!("game server {id}: its spec: {e}"),
            }
        } else if st["want_running"] == true && r.held {
            keep_stopped(&host, &c, &r);
        } else if st["asleep"] == true {
            put_to_sleep(&host, &c, &r);
        }
    });
}

/// `f` for each server due a look, each on a thread of its own holding the
/// server's channel; one still held (a look under way, or an ask) is passed
/// over until next time
fn each_alone(games: &Games, list: Vec<Record>, f: impl Fn(Record, Held) + Send + Sync + 'static) {
    let f = Arc::new(f);
    for r in list {
        if !games.due(&r.settings.id, Instant::now()) {
            continue;
        }
        let Some(held) = games.channels.take(&r.settings.id, Duration::ZERO) else { continue };
        let f = f.clone();
        std::thread::spawn(move || f(r, held));
    }
}

/// Each game server's open ports said to the box's network, which closes the
/// rest to guests (games.md, How a guest's device reaches its server). Said
/// again every OPEN_EVERY: that service may have started since. The faults, in
/// words
pub fn say_ports(host: &Mutex<Host>, catalogue: &Catalogue) -> Vec<String> {
    let (c, list) = {
        let h = host.lock().unwrap_or_else(|p| p.into_inner());
        let list: Vec<Record> = h.state.computers.values().filter(|r| r.settings.os == Os::Games && r.running && r.trashed.is_none()).cloned().collect();
        (h.config.clone(), list)
    };
    let one = |r: &Record| -> Result<(), String> {
        let Some((tcp, udp)) = ports_now(&c, &r.settings.id, catalogue)? else { return Ok(()) };
        for n in &r.settings.networks {
            attach::open(&c.attach, n, &tcp, &udp)?;
        }
        Ok(())
    };
    list.iter().filter_map(|r| one(r).err().map(|e| format!("game server {}: its ports for guests: {e}", r.settings.id))).collect()
}

pub fn watch(host: Arc<Mutex<Host>>, games: Arc<Games>) {
    // on a thread of its own: a slow network service holds up no server
    let (h, g) = (host.clone(), games.clone());
    std::thread::spawn(move || {
        let mut before = vec![];
        loop {
            let faults = say_ports(&h, &g.catalogue);
            if faults != before {
                faults.iter().for_each(|f| eprintln!("{f}"));
                before = faults;
            }
            std::thread::sleep(OPEN_EVERY);
        }
    });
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
    Configure {
        settings: Settings,
        /// higher for each form its owner's devices give this server; None
        /// from an app of before the numbers
        #[serde(default)]
        number: Option<u64>,
    },
    Settings,
    Backups,
    BackupGet { save: u64, offset: u64 },
    BackupPut {
        offset: u64,
        bytes_b64: String,
        end: bool,
        /// the whole's, with its last piece
        #[serde(default)]
        sha256: String,
    },
    /// a new system disk from the box's games image, with its runner; the
    /// game, its world, its backups and its settings stay
    Rebuild,
    /// what its VM uses now of what it has: processor, memory and disks
    Now,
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
pub fn game(host: &Arc<Mutex<Host>>, games: &Arc<Games>, line: &str) -> Value {
    let r = parse(line).and_then(|a| {
        let (c, r, busy) = {
            let h = host::lock(host);
            let r = server_of(&h.state, &a.node).filter(|r| r.trashed.is_none()).cloned().ok_or("no game server by that node on this box")?;
            let busy = h.is_busy(&r.settings.id);
            (h.config.clone(), r, busy)
        };
        let id = r.settings.id.clone();
        let up = !busy && host::running(&c, &id);
        if r.moving == Some(Moving::Leaving) && matches!(a.verb, Some(Verb::Configure { .. } | Verb::Rebuild)) {
            return Err("that server is moving to another box".into());
        }
        // not up yet: said from what the box knows, nothing waited for
        if up {
            boots(&c, games, std::slice::from_ref(&r));
        }
        if let (Some(req), true, Some((since, printed))) = (&a.req, up, games.silent(&id, Instant::now())) {
            return match req["do"].as_str() {
                Some("status") => {
                    let k = kept(&c, &id)?;
                    Ok(json!({"vm": true, "spec": false, "status": null, "want_running": true, "asleep": false, "silent": since.as_secs(), "game": game_of(k.as_ref()),
                        "renew": host::behind(&c.images, &r), "rebuildFailed": games.not_rebuilt(&id)}))
                }
                Some("console") => Ok(printed.lock().unwrap_or_else(|p| p.into_inner()).after(req["after"].as_u64().unwrap_or(0))),
                _ => Err(NOT_UP.into()),
            };
        }
        // told by the box and the VM's system: the game is not waited for
        if let Some(Verb::Now) = a.verb {
            return games.now.answer(host, &a.node).map(|v| json!({"running": v["running"], "cpu": v["cpu"], "cpuMillis": v["cpuMillis"], "memory": v["memory"], "home": v["home"], "since": v["since"]}));
        }
        let _places = games.places(&id, QUEUE_WAIT)?;
        match (a.verb, a.req) {
            (Some(Verb::Configure { settings, number }), _) => {
                // one form at a time: its number is compared and kept with it
                static ONE: Mutex<()> = Mutex::new(());
                let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
                let n = newer(kept_number(&c, &id)?, number)?;
                let old = kept(&c, &id)?;
                let k = spec::configure(&games.catalogue, old.as_ref(), settings, &mut random)?;
                // the number first: cut short here, the same form is given again
                host::replace_file(&number_path(&c, &id), n.to_string().as_bytes(), host::own_uid(), 0o600)?;
                keep(&c, &id, &k)?;
                numbered(spec::shown(&games.catalogue, &k)?, n)
            }
            (Some(Verb::Settings), _) => {
                numbered(spec::shown(&games.catalogue, &kept(&c, &id)?.ok_or("no settings yet")?)?, kept_number(&c, &id)?.unwrap_or(0))
            }
            (Some(Verb::Backups), _) if up => ask(&c, &r, &json!({"do": "backups"}), STATUS_WAIT, LINE_MAX).map(|l| with_worlds(&l)),
            (Some(Verb::Backups), _) => Ok(asleep_backups(asleep_meta(&c, &id))),
            (Some(Verb::BackupGet { save, offset }), _) if up => {
                let req = json!({"do": "backup-read", "save": save, "offset": offset});
                ask(&c, &r, &req, deadline(&req), LINE_MAX)
            }
            (Some(Verb::BackupGet { save, offset }), _) => asleep_piece(&c, &id, save, offset),
            (Some(Verb::BackupPut { offset, bytes_b64, end, sha256 }), _) if up => {
                let req = json!({"do": "backup-write", "offset": offset, "bytes_b64": bytes_b64, "end": end, "sha256": sha256});
                ask(&c, &r, &req, deadline(&req), LINE_MAX)
            }
            (Some(Verb::BackupPut { .. }), _) => Err("start the server to put a backup back".into()),
            (Some(Verb::Rebuild), _) if busy => Err("the server is busy with an order".into()),
            (Some(Verb::Rebuild), _) if !host::behind(&c.images, &r) => Err("this server's system is its box's newest already".into()),
            (Some(Verb::Rebuild), _) => {
                let (host, games, id) = (host.clone(), games.clone(), id.clone());
                games.rebuilt(&id, None);
                // its VM is shut down first, which takes longer than an ask may
                std::thread::spawn(move || {
                    let Err(e) = host::work_as(&host, None, |h| h.begin(Order::Rebuild { id: id.clone(), os: None, wipe: false })) else { return };
                    eprintln!("game server {id}: not rebuilt: {e}");
                    games.rebuilt(&id, Some(&e));
                    // the app had its game save and stop for this. In a VM that
                    // never went off it runs again; one brought up again runs it
                    // by itself
                    if host::running(&c, &id) {
                        let _place = games.channels.take(&id, QUEUE_WAIT);
                        if let Err(e) = ask(&c, &r, &json!({"do": "start"}), STATUS_WAIT, STATUS_CAP) {
                            eprintln!("game server {id}: its game not started again: {e}");
                        }
                    }
                });
                Ok(json!({"rebuilding": true}))
            }
            (None, Some(req)) if up => {
                let plays = || Ok(kept(&c, &id)?.and_then(|k| spec::world_played(&k)));
                // one refused for its world leaves the hold as it was
                let v = with_a_world(&req, plays, |req| asked(host, &id, req, |q| ask(&c, &r, q, deadline(q), LINE_MAX)))?;
                if req["do"] == "status" {
                    let k = kept(&c, &id)?;
                    let waiting = v["spec"] == false && k.is_none();
                    note_arrived(&c, &r, &v);
                    let mut v = told(v, waiting)?;
                    v["arrived"] = json!(r.moving.is_some_and(|m| m != Moving::Leaving) && host::dirs(&c, &id).disks.join(ARRIVED).exists());
                    v["game"] = game_of(k.as_ref());
                    v["renew"] = json!(host::behind(&c.images, &r));
                    v["rebuildFailed"] = json!(games.not_rebuilt(&id));
                    return Ok(v);
                }
                Ok(v)
            }
            (None, Some(req)) if req["do"] == "status" => {
                Ok(json!({"vm": false, "spec": false, "status": null, "want_running": r.running, "asleep": r.asleep, "busy": busy, "game": game_of(kept(&c, &id)?.as_ref()), "renew": host::behind(&c.images, &r), "rebuildFailed": games.not_rebuilt(&id)}))
            }
            (None, Some(_)) if busy => Err("the server is busy with an order".into()),
            (None, Some(_)) => Err(if r.asleep { "the server is asleep" } else { "the server is not running" }.into()),
            (Some(Verb::Now), _) | (None, None) => Err("nothing asked".into()),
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
    use commonty_compute_box::games::{forget, FILES};
    use commonty_compute_box::computer::{Computer, Nic, Where, GIB};

    #[test]
    fn a_stop_holds_the_game_and_a_start_or_roll_back_lets_it_go() {
        assert_eq!(holds(Some("stop")), Some(true));
        assert_eq!(holds(Some("start")), Some(false));
        assert_eq!(holds(Some("rollback")), Some(false));
        for other in ["status", "save", "restore", "say", "console"] {
            assert_eq!(holds(Some(other)), None, "{other}");
        }
    }

    // the hold as a watcher would find it while a person's ask is under way,
    // after it, and while the watcher is kept off the server
    #[test]
    fn a_start_lets_the_hold_go_before_it_is_asked() {
        let dir = std::env::temp_dir().join(format!("compute-games-hold-{}", std::process::id()));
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
        let id = "1111111111111111";
        h.state.computers.insert(id.into(), record(id, Os::Games, "craft.dana"));
        let host = Mutex::new(h);
        let held = || host::lock(&host).state.computers[id].held;
        let run = |verb: &str, answer: Result<(), &str>, wanted: bool| {
            let mut seen = vec![];
            let _ = asked(&host, id, &json!({"do": verb}), |q| {
                if q["do"] == "status" {
                    return Ok(json!({ "want_running": wanted }));
                }
                seen.push(held());
                answer.map(|()| json!({})).map_err(String::from)
            });
            seen
        };
        // a stop holds once taken, not before and not where refused
        assert_eq!(run("stop", Err("refused"), true), [false]);
        assert!(!held());
        assert_eq!(run("stop", Ok(()), false), [false]);
        assert!(held());
        // a start or roll back the runner did not take holds as before
        assert_eq!(run("start", Err("the server has no spec yet"), false), [false], "let go while asked");
        assert!(held());
        assert_eq!(run("rollback", Err("no complete save"), false), [false]);
        assert!(held());
        // one taken whose answer was lost leaves it let go
        run("start", Err("timed out"), true);
        assert!(!held());
        // and one that was never held is not held by a refusal
        run("start", Err("refused"), false);
        assert!(!held());
        // the watcher passes over a server whose ask is under way
        let games = Games::default();
        let asking = games.places(id, Duration::ZERO).unwrap();
        let (looked, seen) = std::sync::mpsc::channel();
        each_alone(&games, vec![record(id, Os::Games, "craft.dana")], move |_, _| looked.send(()).unwrap());
        assert!(seen.recv_timeout(Duration::from_millis(200)).is_err());
        drop(asking);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_vm_is_silent_until_its_runner_answers() {
        let g = Games::default();
        let (t, at) = (Instant::now(), g.born + 1);
        assert!(g.silent("a", t).is_none(), "nothing known of it");
        g.looked("a", false, t);
        assert!(g.runs("a", (1, at, 0), t));
        assert!(g.due("a", t), "a new one is looked at at once");
        assert!(!g.runs("a", (1, at, 0), t + Duration::from_secs(5)), "the same one");
        let (since, printed) = g.silent("a", t + Duration::from_secs(200)).unwrap();
        assert_eq!(since.as_secs(), 200);
        printed.lock().unwrap().add(b"Failed to mount /home.\r\n");
        assert_eq!(printed.lock().unwrap().after(0), json!({"lines": [[0, "Failed to mount /home."]], "next": 1, "boot": true}));
        g.answered("a");
        assert!(g.silent("a", t).is_none());
        // started again: waited for anew, and what the one before printed is gone
        assert!(g.runs("a", (2, at, 0), t));
        assert_eq!(g.silent("a", t).unwrap().1.lock().unwrap().after(0)["next"], 0);
        // one from before this service may have answered the service before it
        assert!(!g.runs("b", (3, at - 1, 0), t));
        assert!(g.silent("b", t).is_none());
    }

    #[test]
    fn a_guests_console_is_text_and_colours_and_only_its_last() {
        assert_eq!(plain(b"[\x1b[0;32m  OK  \x1b[0m] Mounted\r\n"), "[\x1b[0;32m  OK  \x1b[0m] Mounted");
        assert_eq!(plain(b"\x1b[2J\x1b[?25l\x1bc\x07a\x1b[1;1Hb\x1b"), "ab");
        assert!(plain(&[b'x'; 5000]).len() <= BOOT_LINE);
        let mut p = Printed::default();
        for n in 0..BOOT_LINES + 3 {
            p.add(format!("{n}\n").as_bytes());
        }
        let all = p.after(0);
        assert_eq!((all["lines"].as_array().unwrap().len(), &all["lines"][0]), (BOOT_LINES, &json!([3, "3"])));
        assert_eq!(p.after(BOOT_LINES as u64 + 2)["lines"], json!([[BOOT_LINES + 2, format!("{}", BOOT_LINES + 2)]]));
    }

    // a form kept by a device and given again late never goes over a newer one
    #[test]
    fn an_older_form_is_refused_and_a_repeat_is_not() {
        assert_eq!(newer(None, Some(7)), Ok(7));
        assert_eq!(newer(Some(7), Some(7)), Ok(7), "the same one again");
        assert_eq!(newer(Some(7), Some(9)), Ok(9));
        assert_eq!(newer(Some(9), Some(7)), Err("newer settings are there already".into()));
        // an app of before the numbers: taken, and what waits from before it is not
        assert_eq!(newer(Some(9), None), Ok(10));
        assert!(newer(Some(10), Some(9)).is_err());
        assert!(parse(r#"{"node":"craft.dana","box":{"do":"configure","number":3,"settings":{"game":{"catalogue":"minecraft"}}}}"#).is_ok());
    }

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
            held: false,
            closing_start: None,
            moving: None,
        }
    }

    // a runner of before calls a save with nothing in it complete
    #[test]
    fn an_empty_backup_is_a_failed_one() {
        let list = json!({"backups": [{"save": 1, "files": 3}, {"save": 2, "files": 0}]});
        assert_eq!(with_worlds(&list), json!({"backups": [{"save": 1, "files": 3}], "failed": "no world found"}));
        assert!(is_empty_save(&list, &json!(2)) && !is_empty_save(&list, &json!(1)));
        let list = json!({"backups": [{"save": 2, "files": 0}, {"save": 3, "files": 4}], "failed": null});
        assert_eq!(with_worlds(&list), json!({"backups": [{"save": 3, "files": 4}], "failed": null}));
        let back = json!({"backups": [{"save": 1, "files": 3}], "failed": null, "moved_back": "it did not start"});
        assert_eq!(with_worlds(&back), back);
        let said = json!({"backups": [{"save": 1, "files": 3}], "failed": "no world found in x"});
        assert_eq!(with_worlds(&said), said);
    }

    #[test]
    fn no_request_loses_a_world_to_a_backup_without_it() {
        let world = ".cache/Saves/Multiplayer/Knox/".to_string();
        // (what it lists, the archive of its save) -> what was asked, the answer
        let run = |req: Value, list: Value, zip: Vec<u8>| {
            let mut asked = vec![];
            let r = with_a_world(&req, || Ok(Some(world.clone())), |q| {
                asked.push(q["do"].as_str().unwrap().to_string());
                Ok(match q["do"].as_str().unwrap() {
                    "backups" => list.clone(),
                    "backup-read" => {
                        let at = q["offset"].as_u64().unwrap() as usize;
                        let piece = &zip[at..zip.len().min(at + PIECE as usize)];
                        json!({"total": zip.len(), "bytes_b64": qmp::b64(piece)})
                    }
                    "save" => json!({"save": 9, "files": 0}),
                    _ => json!({"files": 1}),
                })
            });
            (asked, r)
        };
        let files = |names: &[&str], filler: usize| {
            let mut z = names[0].as_bytes().to_vec();
            z.resize(z.len() + filler, 0);
            names.iter().for_each(|n| z.extend(n.as_bytes()));
            z
        };
        for word in ["rollback", "restore"] {
            let back = json!({"do": word, "save": 1});
            let of = |files: u64, new: bool| {
                let mut l = json!({"backups": [{"save": 1, "files": files}]});
                if new {
                    l["failed"] = Value::Null;
                }
                l
            };
            let (asked, r) = run(back.clone(), of(0, true), vec![]);
            assert!(r.is_err() && asked == ["backups"], "{asked:?}");
            // a runner of now looks for itself
            assert_eq!(run(back.clone(), of(3, true), vec![]).0, ["backups", word]);
            // one of before: rules alone, or a world this server does not play
            for other in [".cache/Server/Knox.ini", ".cache/Saves/Multiplayer/Pelican/map.bin"] {
                for filler in [0, 9 << 20] {
                    let (asked, r) = run(back.clone(), of(3, false), files(&[other], filler));
                    assert!(r.is_err() && !asked.contains(&word.to_string()), "{asked:?}");
                }
            }
            // its own, the first or named only in the list at the end
            for names in [&[".cache/Saves/Multiplayer/Knox/map.bin"][..], &[".cache/Saves/Multiplayer/Aaa/map.bin", ".cache/Saves/Multiplayer/Knox/map.bin"]] {
                let (asked, r) = run(back.clone(), of(3, false), files(names, 9 << 20));
                assert!(r.is_ok() && asked.last().unwrap() == word, "{asked:?}");
            }
        }
        let (asked, r) = run(json!({"do": "save"}), json!({}), vec![]);
        assert_eq!((asked, r), (vec!["save".to_string()], Err("no world found".into())));
        assert!(run(json!({"do": "players"}), json!({}), vec![]).1.is_ok());
    }

    #[test]
    fn a_failed_backup_is_still_told_while_the_server_sleeps() {
        let dir = std::env::temp_dir().join(format!("compute-games-failed-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let meta = || serde_json::from_slice::<Value>(&fs::read(dir.join(ASLEEP_META)).ok()?).ok();
        assert_eq!(asleep_backups(meta()), json!({"backups": [], "failed": null}));
        keep_failed(&dir, &json!("no world found")).unwrap();
        assert_eq!(asleep_backups(meta()), json!({"backups": [], "failed": "no world found"}));
        // beside a copy, which stays as it is
        let copy = json!({"save": 4, "at": 9, "bytes": 5, "files": 2, "copy": true});
        fs::write(dir.join(ASLEEP_META), copy.to_string()).unwrap();
        keep_failed(&dir, &json!("no world found")).unwrap();
        assert_eq!(asleep_backups(meta()), json!({"backups": [copy], "failed": "no world found"}));
        keep_failed(&dir, &Value::Null).unwrap();
        assert_eq!(asleep_backups(meta()), json!({"backups": [copy], "failed": null}));
        // a record that does not read is left as it is
        fs::write(dir.join(ASLEEP_META), "{").unwrap();
        assert!(keep_failed(&dir, &json!("no world found")).is_err());
        assert_eq!(fs::read_to_string(dir.join(ASLEEP_META)).unwrap(), "{");
        // the empty copy a box of before took out
        assert_eq!(asleep_backups(Some(json!({"save": 5, "bytes": 22, "files": 0, "copy": true}))), json!({"backups": [], "failed": "no world found"}));
        fs::remove_dir_all(&dir).unwrap();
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
        assert_eq!(qmp::b64_decode(&qmp::b64(b"hello, world")).unwrap(), b"hello, world");
        assert!(qmp::b64_decode("a").is_none());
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
        fs::create_dir_all(cfg.state.join("keys")).unwrap();
        fs::write(cfg.state.join("keys").join(id), hex::encode([7u8; 32])).unwrap();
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
        // sealed on disk: no setting or password readable there, and a
        // changed byte opens nothing
        let raw = fs::read(settings_path(&cfg, id)).unwrap();
        let rcon = k.env.values().find(|v| v.len() == 20).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("minecraft") && !String::from_utf8_lossy(&raw).contains(rcon.as_str()));
        let mut bent = raw.clone();
        *bent.last_mut().unwrap() ^= 1;
        fs::write(settings_path(&cfg, id), &bent).unwrap();
        assert!(kept(&cfg, id).is_err());
        // another computer's key opens nothing either
        fs::write(settings_path(&cfg, id), &raw).unwrap();
        fs::write(cfg.state.join("keys").join(id), hex::encode([8u8; 32])).unwrap();
        assert!(kept(&cfg, id).is_err());
        fs::write(cfg.state.join("keys").join(id), hex::encode([7u8; 32])).unwrap();
        // the asleep copy: pieces sealed one by one, served a piece at a time
        let disks = host::dirs(&cfg, id).disks;
        let key = sealing_key(&cfg, id).unwrap();
        let zip: Vec<u8> = (0..PIECE + 10).map(|i| (i % 251) as u8).collect();
        let mut file = seal(&key, &piece_aad(id, 4, 0, false), &zip[..PIECE as usize]);
        file.extend(seal(&key, &piece_aad(id, 4, 1, true), &zip[PIECE as usize..]));
        fs::write(disks.join(ASLEEP_COPY), &file).unwrap();
        fs::write(disks.join(ASLEEP_META), json!({"save": 4, "bytes": PIECE + 10}).to_string()).unwrap();
        let a = asleep_piece(&cfg, id, 4, 0).unwrap();
        assert_eq!((a["end"].clone(), qmp::b64_decode(a["bytes_b64"].as_str().unwrap()).unwrap().len() as u64), (json!(false), PIECE));
        let b = asleep_piece(&cfg, id, 4, PIECE).unwrap();
        assert_eq!(b["end"], true);
        assert_eq!(qmp::b64_decode(b["bytes_b64"].as_str().unwrap()).unwrap(), &zip[PIECE as usize..]);
        assert!(asleep_piece(&cfg, id, 4, 3).is_err(), "a piece at a time");
        assert!(asleep_piece(&cfg, id, 5, 0).is_err(), "another save is in the server");
        // pieces swapped do not open
        let mut swapped = seal(&key, &piece_aad(id, 4, 1, true), &zip[PIECE as usize..]);
        swapped.extend(seal(&key, &piece_aad(id, 4, 0, false), &zip[..PIECE as usize]));
        fs::write(disks.join(ASLEEP_COPY), &swapped).unwrap();
        assert!(asleep_piece(&cfg, id, 4, 0).is_err());
        // a wipe, or another OS: everything kept for the server goes
        fs::write(disks.join("asleep.zip.part"), b"x").unwrap();
        forget(&disks).unwrap();
        assert!(FILES.iter().all(|f| !disks.join(f).exists()));
        forget(&disks).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pieces_are_held_to_the_copys_rules() {
        let piece = |n: u64, total: u64, end: bool| json!({"total": total, "end": end, "bytes_b64": qmp::b64(&vec![1u8; n as usize])});
        let mut t = None;
        let (b, last) = check_piece(&piece(PIECE, PIECE + 3, false), 0, &mut t).unwrap();
        assert_eq!((b.len() as u64, last), (PIECE, false));
        assert!(check_piece(&piece(3, PIECE + 3, true), PIECE, &mut t).unwrap().1);
        assert!(check_piece(&piece(3, PIECE + 3, true), PIECE, &mut Some(PIECE + 4)).is_err(), "the total changed");
        assert!(check_piece(&piece(10, PIECE + 3, false), 0, &mut None).is_err(), "short before the last");
        assert!(check_piece(&piece(3, PIECE + 3, false), PIECE, &mut None).is_err(), "the last not said so");
        assert!(check_piece(&piece(3, COPY_MAX + 1, false), 0, &mut None).is_err(), "too large, said up front");
        assert!(check_piece(&json!({"total": 3, "end": true, "bytes_b64": "!!"}), 0, &mut None).is_err());
    }

    #[test]
    fn a_runners_odd_status_is_an_error_not_a_panic() {
        assert_eq!(told(json!({"spec": false}), true).unwrap(), json!({"spec": false, "vm": true, "waiting": "no settings yet"}));
        for odd in [json!("running"), json!([1]), json!(7), Value::Null] {
            assert!(told(odd, false).is_err());
        }
    }

    // a player's status names the game, never more of the settings
    #[test]
    fn the_status_names_the_game() {
        let k = |game| Kept { settings: Settings { game, settings: Default::default(), update_on_start: false, auto_stop: None, auto_stop_after_secs: None, backup_every_secs: None }, env: Default::default() };
        assert_eq!(game_of(Some(&k(spec::Choice::Catalogue("valheim".into())))), json!("valheim"));
        let custom = commonty_games_core::catalogue::bundled().game("valheim").unwrap().clone();
        assert_eq!(game_of(Some(&k(spec::Choice::Custom(Box::new(custom))))), json!("custom"));
        assert_eq!(game_of(None), Value::Null);
    }

    #[test]
    fn one_under_way_and_one_waiting_per_server_and_a_box_wide_cap() {
        let g = Games::default();
        let a = g.queue("a").unwrap();
        let b = g.queue("a").unwrap();
        assert!(g.queue("a").is_none(), "a third is refused");
        assert!(g.queue("b").is_some(), "another server's are not");
        drop(a);
        assert!(g.queue("a").is_some());
        drop(b);
        let slots: Vec<_> = (0..AT_ONCE).map(|_| g.slot().unwrap()).collect();
        assert!(g.slot().is_none());
        drop(slots);
        assert!(g.slot().is_some(), "given back on drop");
    }

    #[test]
    fn a_failing_server_is_looked_at_less_often() {
        let g = Games::default();
        let t = Instant::now();
        assert!(g.due("a", t));
        g.looked("a", false, t);
        assert!(!g.due("a", t) && g.due("a", t + WATCH_EVERY) && g.due("b", t));
        g.looked("a", false, t);
        g.looked("a", false, t);
        assert!(!g.due("a", t + WATCH_EVERY * 3) && g.due("a", t + WATCH_EVERY * 4));
        for _ in 0..20 {
            g.looked("a", false, t);
        }
        assert!(g.due("a", t + BACKOFF_MAX), "never longer than a minute");
        g.looked("a", true, t);
        assert!(g.due("a", t));
    }

    // whoever is on is told; with nobody on, no list, or no way to say it,
    // the stop waits for nothing
    #[test]
    fn players_are_told_before_their_server_stops() {
        for (players, says, told) in [(json!(["ana"]), true, true), (json!(["ana"]), false, false), (json!([]), true, false), (Value::Null, true, false)] {
            let mut asked = vec![];
            let waits = warn_through(|req, _| {
                let verb = req["do"].as_str().unwrap().to_string();
                asked.push(verb.clone());
                match verb.as_str() {
                    "say" if !says => Err("this game has no such command".into()),
                    "say" => {
                        assert!(!req["text"].as_str().unwrap().contains("saved"), "nothing is saved yet");
                        Ok(json!({}))
                    }
                    _ => Ok(json!({"players": players})),
                }
            });
            assert_eq!(waits, told, "{players} {says}");
            assert_eq!(asked.contains(&"say".to_string()), players.as_array().is_some_and(|l| !l.is_empty()));
        }
    }

    // a server moves with its world and its mods, or not at all
    #[test]
    fn a_move_takes_neither_nothing_nor_a_part() {
        let cfg = scratch_config("part");
        let id = "1111111111111111";
        fs::create_dir_all(host::dirs(&cfg, id).disks).unwrap();
        fs::create_dir_all(cfg.state.join("keys")).unwrap();
        fs::write(cfg.state.join("keys").join(id), hex::encode([7u8; 32])).unwrap();
        let r = record(id, Os::Games, "craft.dana");
        let leaving = Record { moving: Some(Moving::Leaving), ..r.clone() };
        let run = |r: &Record, saved: Value, light: bool| {
            world_out(&cfg, r, Instant::now() + Duration::from_secs(5), |_| Ok(()), |req, _| {
                Ok(match req["do"].as_str().unwrap() {
                    "backups" => json!({"backups": [{"save": 3, "at": 9, "without_mods": light}]}),
                    "save" => saved.clone(),
                    "backup-read" => json!({"total": 5, "end": true, "bytes_b64": qmp::b64(b"world")}),
                    _ => json!({"spec": true, "status": {"status": "stopped"}}),
                })
            }, |_| {})
        };
        let whole = json!({"save": 3, "files": 2});
        assert_eq!(run(&leaving, json!({"save": 3, "files": 0}), false).unwrap_err(), "no world found");
        assert!(run(&leaving, whole.clone(), true).unwrap_err().contains("too large"));
        assert!(!commonty_compute_box::games::world_out(&host::dirs(&cfg, id).disks).unwrap());
        // a stop's copy says so instead
        run(&r, whole.clone(), true).unwrap();
        assert_eq!(asleep_meta(&cfg, id).unwrap()["without_mods"], true);
        run(&leaving, whole, false).unwrap();
        assert!(commonty_compute_box::games::world_out(&host::dirs(&cfg, id).disks).unwrap());
        let _ = fs::remove_dir_all(cfg.state.parent().unwrap());
    }

    // a stop for good and a move take the world out once its game has
    // stopped, never what an earlier stop left
    #[test]
    fn the_world_is_taken_out_as_its_game_left_it() {
        let cfg = scratch_config("final");
        let id = "1111111111111111";
        let dir = host::dirs(&cfg, id).disks;
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(cfg.state.join("keys")).unwrap();
        fs::write(cfg.state.join("keys").join(id), hex::encode([7u8; 32])).unwrap();
        fs::write(dir.join(ASLEEP_META), r#"{"save":1,"at":1,"bytes":1,"final":true}"#).unwrap();
        fs::write(dir.join(ASLEEP_COPY), b"old").unwrap();
        let r = record(id, Os::Games, "craft.dana");
        let leaving = Record { moving: Some(Moving::Leaving), ..r.clone() };
        // as a runner of before moves is: its game comes up, whatever it is told
        let run = |r: &Record, said: &mut Vec<&'static str>, up_after: usize, stops: bool| {
            let given = std::cell::Cell::new(false);
            let (mut asked, mut looks) = (vec![], 0);
            let done = world_out(&cfg, r, Instant::now() + Duration::from_secs(5), |_| { given.set(true); Ok(()) }, |req, _| {
                let what = req["do"].as_str().unwrap();
                if what != "status" {
                    asked.push(what.to_string());
                }
                Ok(match what {
                    "status" => {
                        looks += 1;
                        match (looks, given.get()) {
                            (n, _) if n <= up_after => return Err("no answer".into()),
                            (_, false) => json!({"spec": false}),
                            (n, _) if n < up_after + 3 => json!({"spec": true, "status": {"status": "installing"}}),
                            _ => json!({"spec": true, "status": {"status": "running"}}),
                        }
                    }
                    "stop" => json!({"status": {"status": if stops { "stopped" } else { "running" }}}),
                    "save" => json!({"save": 3}),
                    "backups" => json!({"backups": [{"save": 2, "at": 5}, {"save": 3, "at": 9}]}),
                    "backup-read" => json!({"total": 5, "end": true, "bytes_b64": qmp::b64(b"world")}),
                    other => panic!("{other}"),
                })
            }, |_| {});
            said.extend(asked.iter().map(|a| match a.as_str() { "stop" => "stop", "save" => "save", "backups" => "backups", _ => "read" }));
            done
        };
        let mut said = vec![];
        run(&leaving, &mut said, 4, true).unwrap();
        assert_eq!(said, ["stop", "save", "backups", "read"]);
        let meta = asleep_meta(&cfg, id).unwrap();
        assert_eq!((meta["save"].as_u64(), meta["final"].as_bool()), (Some(3), Some(true)));
        assert_eq!(meta["sha256"], hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"world")));
        assert!(commonty_compute_box::games::world_out(&dir).unwrap());
        // a game that goes on: nothing is taken for its world, not the last
        // stop's either
        assert_eq!(run(&leaving, &mut vec![], 0, false).unwrap_err(), "its game did not stop");
        assert!(!commonty_compute_box::games::world_out(&dir).unwrap() && !dir.join(ASLEEP_COPY).exists());
        // an owner's stop never waits for a guest that says nothing
        assert_eq!(run(&r, &mut vec![], 1, true).unwrap_err(), "no answer");
        let _ = fs::remove_dir_all(cfg.state.parent().unwrap());
    }

    fn scratch_config(name: &str) -> Config {
        let dir = std::env::temp_dir().join(format!("compute-games-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("images")).unwrap();
        serde_json::from_value(json!({
            "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [100, 101],
            "state": dir.join("state"), "run": dir.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": dir.join("images"), "nested": false,
            "attach": "/a", "systemd_run": "/s", "systemctl": "/c", "mkfs_fat": "/m", "mcopy": "/mc",
            "cpu_millis": 3000, "memory": 5u64 << 30,
        }))
        .unwrap()
    }

    #[test]
    fn a_request_that_is_no_object_is_refused_not_a_panic() {
        let cfg = scratch_config("noobject");
        let r = record("1111111111111111", Os::Games, "craft.dana");
        for odd in [json!("status"), json!([1]), json!(3)] {
            let e = ask(&cfg, &r, &odd, Duration::from_secs(1), STATUS_CAP).unwrap_err();
            assert!(e.contains("object"), "{e}");
        }
        let _ = fs::remove_dir_all(cfg.state.parent().unwrap());
    }

    #[test]
    fn one_servers_asks_take_one_place_on_the_box_at_most() {
        let g = Arc::new(Games::default());
        // a runner holding its channel: its next ask waits, and holds no
        // place on the box while it does
        let busy = g.channels.take("a", Duration::ZERO).unwrap();
        let waiter = {
            let g = g.clone();
            std::thread::spawn(move || g.places("a", Duration::from_secs(5)).map(|_| ()))
        };
        std::thread::sleep(Duration::from_millis(200));
        let slots: Vec<_> = (0..AT_ONCE).map(|_| g.slot().expect("every place on the box is free")).collect();
        drop(slots);
        assert!(g.places("a", Duration::ZERO).is_err(), "one under way and one waiting, no more");
        assert!(g.places("b", Duration::ZERO).is_ok(), "another server's asks go on");
        drop(busy);
        assert!(waiter.join().unwrap().is_ok());
        let all: Vec<_> = (0..AT_ONCE).map(|_| g.slot().unwrap()).collect();
        assert_eq!(g.places("c", Duration::ZERO).err().unwrap(), "the box is busy");
        drop(all);
        assert!(g.queue("c").is_some() && g.channels.take("c", Duration::ZERO).is_some(), "a refused ask gives back what it held");
    }

    #[test]
    fn a_hung_runner_holds_up_only_its_own_status() {
        let g = Arc::new(Games::default());
        let (hung, done) = (record("aaaaaaaaaaaaaaaa", Os::Games, "a.dana"), record("bbbbbbbbbbbbbbbb", Os::Games, "b.dana"));
        let (tx, rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let look_at = move |r: Record, held: Held| {
            if r.settings.id.starts_with('a') {
                let _ = release_rx.lock().unwrap().recv_timeout(Duration::from_secs(10));
            } else {
                // its place given back before the word goes out: the next look
                // may come at once, and passes over whoever still holds one
                drop(held);
                tx.send(r.settings.id).unwrap();
            }
        };
        let f = Arc::new(look_at);
        let each = || {
            let f = f.clone();
            each_alone(&g, vec![hung.clone(), done.clone()], move |r, h| f(r, h))
        };
        let t = Instant::now();
        each();
        assert!(t.elapsed() < Duration::from_secs(1), "the look is not held up");
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "bbbbbbbbbbbbbbbb");
        // the other's look says its id before it lets its server go: wait for
        // that, or the next look passes it over too
        drop(g.channels.take("bbbbbbbbbbbbbbbb", Duration::from_secs(2)).expect("its look ends"));
        // the hung one is still held: passed over, the other looked at again
        each();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "bbbbbbbbbbbbbbbb");
        assert!(g.channels.take("aaaaaaaaaaaaaaaa", Duration::ZERO).is_none());
        release_tx.send(()).unwrap();
        assert!(g.channels.take("aaaaaaaaaaaaaaaa", Duration::from_secs(2)).is_some());
    }

    #[test]
    fn the_copy_taken_out_is_sealed_within_its_time_and_whole_or_gone() {
        let cfg = scratch_config("takeout");
        let id = "1111111111111111";
        let dir = host::dirs(&cfg, id).disks;
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(cfg.state.join("keys")).unwrap();
        fs::write(cfg.state.join("keys").join(id), hex::encode([7u8; 32])).unwrap();
        let key = sealing_key(&cfg, id).unwrap();
        let zip: Vec<u8> = b"a world of blocks ".iter().copied().cycle().take((2 * PIECE + 5) as usize).collect();
        let runner = |zip: &[u8], req: &Value| {
            let at = req["offset"].as_u64().unwrap() as usize;
            let end = (at + PIECE as usize).min(zip.len());
            Ok(json!({"total": zip.len(), "end": end == zip.len(), "bytes_b64": qmp::b64(&zip[at..end])}))
        };
        let newest = json!({"save": 4, "at": 9, "files": 2, "without_mods": true});
        let mut asked = 0;
        take_out(&key, id, &newest, &dir, Instant::now() + Duration::from_secs(60), |req, _| {
            asked += 1;
            runner(&zip, req)
        })
        .unwrap();
        assert_eq!(asked, 3);
        assert_eq!(asleep_backups(asleep_meta(&cfg, id))["backups"][0]["without_mods"], true);
        let raw = fs::read(dir.join(ASLEEP_COPY)).unwrap();
        assert!(!raw.windows(18).any(|w| w == b"a world of blocks "), "sealed at rest");
        assert!(!dir.join("asleep.zip.part").exists());
        let mut back = vec![];
        for i in 0..3 {
            let p = asleep_piece(&cfg, id, 4, i * PIECE).unwrap();
            back.extend(qmp::b64_decode(p["bytes_b64"].as_str().unwrap()).unwrap());
        }
        assert!(back == zip, "served back whole");
        // within its time: every ask is given no more than what is left,
        // and a copy that runs over leaves nothing behind
        fs::remove_file(dir.join(ASLEEP_COPY)).unwrap();
        let until = Instant::now() + Duration::from_millis(300);
        let e = take_out(&key, id, &newest, &dir, until, |req, limit| {
            assert!(Instant::now() + limit <= until + Duration::from_millis(5), "an ask given more than the copy's time");
            std::thread::sleep(Duration::from_millis(200));
            runner(&zip, req)
        })
        .unwrap_err();
        assert!(e.contains("too long"), "{e}");
        assert!(!dir.join("asleep.zip.part").exists() && !dir.join(ASLEEP_COPY).exists());
        // a runner that bends the rules midway leaves nothing either
        let e = take_out(&key, id, &newest, &dir, Instant::now() + Duration::from_secs(60), |req, _| {
            let mut p = runner(&zip, req)?;
            if req["offset"] != 0 {
                p["total"] = json!(zip.len() + 1);
            }
            Ok(p)
        })
        .unwrap_err();
        assert!(e.contains("changed"), "{e}");
        assert!(!dir.join("asleep.zip.part").exists() && !dir.join(ASLEEP_COPY).exists());
        let _ = fs::remove_dir_all(cfg.state.parent().unwrap());
    }

    // guests' ports are those of the game that runs, not of settings saved
    // while it does
    #[test]
    fn guests_ports_are_the_running_games() {
        let c = scratch_config("ports");
        let g = commonty_games_core::catalogue::bundled();
        let id = "g1";
        fs::create_dir_all(host::dirs(&c, id).disks).unwrap();
        fs::create_dir_all(c.state.join("keys")).unwrap();
        fs::write(c.state.join("keys").join(id), hex::encode([7u8; 32])).unwrap();
        assert_eq!(ports_now(&c, id, &g).unwrap(), None);
        let save = |game: &str, env: &[(&str, &str)]| {
            let mut k = spec::configure(&g, None, serde_json::from_value(json!({ "game": { "catalogue": game }, "settings": {}, "update_on_start": false })).unwrap(), &mut random).unwrap();
            k.env.extend(env.iter().map(|(a, b)| (a.to_string(), b.to_string())));
            keep(&c, id, &k).unwrap();
            k
        };
        let start = |k: &Kept| {
            let s = spec::spec(&g, k, 1024).unwrap();
            ports_given(&c, id, &s.game, &s.env).unwrap();
        };
        let now = || ports_now(&c, id, &g).unwrap().unwrap();
        // one that runs since before: its game's ports, or closed where only a password guards it
        save("valheim", &[]);
        assert!(now().1.contains(&2456));
        save("sven-co-op", &[]);
        assert_eq!(now(), (vec![], vec![]));
        let weak = save("sven-co-op", &[("RCON_PASSWORD", "hunter2")]);
        start(&weak);
        assert_eq!(now(), (vec![], vec![]));
        // a strong one saved, the game not started again: still the weak one's
        let strong = save("sven-co-op", &[]);
        assert_eq!(now(), (vec![], vec![]));
        start(&strong);
        assert!(now().1.contains(&27015));
        fs::remove_dir_all(c.state.parent().unwrap()).unwrap();
    }

    #[test]
    fn what_cannot_be_removed_fails_the_wipe() {
        let cfg = scratch_config("wipe");
        let id = "1111111111111111";
        let dir = host::dirs(&cfg, id).disks;
        fs::create_dir_all(dir.join(ASLEEP_COPY).join("inside")).unwrap();
        fs::write(dir.join(SETTINGS), b"sealed").unwrap();
        assert!(forget(&dir).unwrap_err().contains(ASLEEP_COPY), "a leftover is an error, never passed over");
        // the rebuild fails before it touches a disk, the world kept as it was
        fs::write(dir.join("root.qcow2"), b"root").unwrap();
        fs::write(dir.join("home.qcow2"), b"home").unwrap();
        fs::write(cfg.images.join("games-1.qcow2"), b"image").unwrap();
        std::os::unix::fs::symlink(cfg.images.join("games-1.qcow2"), cfg.images.join("games.qcow2")).unwrap();
        let mut h = Host::open(cfg.clone()).unwrap();
        let mut r = record(id, Os::Games, "craft.dana");
        r.running = false;
        r.asleep = false;
        h.state.computers.insert(id.into(), r);
        let job = h.begin(Order::Rebuild { id: id.into(), os: None, wipe: true }).unwrap();
        let e = job.run(&|_| Ok(())).err().unwrap();
        assert!(e.contains(ASLEEP_COPY), "{e}");
        assert_eq!((fs::read(dir.join("root.qcow2")).unwrap(), fs::read(dir.join("home.qcow2")).unwrap()), (b"root".to_vec(), b"home".to_vec()));
        let _ = fs::remove_dir_all(cfg.state.parent().unwrap());
    }

    // the box tells of a newer games image, and only then puts a server on it,
    // its /home never touched
    #[test]
    fn a_server_is_rebuilt_only_when_its_box_has_a_newer_system() {
        let cfg = scratch_config("rebuild");
        let id = "1111111111111111";
        let dir = host::dirs(&cfg, id).disks;
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("root.qcow2"), b"root").unwrap();
        fs::write(dir.join("home.qcow2"), b"home").unwrap();
        fs::write(cfg.images.join("games-2.qcow2"), b"image").unwrap();
        std::os::unix::fs::symlink(cfg.images.join("games-2.qcow2"), cfg.images.join("games.qcow2")).unwrap();
        let newest = format!("games-{}.qcow2", host::image_tag(&cfg.images, Os::Games).unwrap());
        let host = Arc::new(Mutex::new(Host::open(cfg.clone()).unwrap()));
        let games = Arc::new(Games::default());
        let made_from = |image: &str| {
            let mut r = record(id, Os::Games, "craft.dana");
            (r.running, r.asleep, r.backing) = (false, false, image.into());
            host::lock(&host).state.computers.insert(id.into(), r);
        };
        let ask = |line: &str| game(&host, &games, line);
        // one that is off uses nothing, and says so without its runner
        made_from(&newest);
        let now = ask(r#"{"node":"craft.dana","box":{"do":"now"}}"#);
        assert_eq!((&now["ok"]["running"], &now["ok"]["cpu"], &now["ok"]["memory"]["used"]), (&json!(false), &Value::Null, &Value::Null), "{now}");
        assert!(now["ok"].get("events").is_none());
        assert!(ask(r#"{"node":"other.dana","box":{"do":"now"}}"#)["error"].is_string());
        let (status, rebuild) = (r#"{"node":"craft.dana","req":{"do":"status"}}"#, r#"{"node":"craft.dana","box":{"do":"rebuild"}}"#);
        made_from(&newest);
        assert_eq!(ask(status)["ok"]["renew"], false);
        assert!(ask(rebuild)["error"].as_str().unwrap().contains("newest already"));
        made_from("games-0.qcow2");
        assert_eq!(ask(status)["ok"]["renew"], true);
        assert_eq!(ask(rebuild)["ok"]["rebuilding"], true);
        // there is no qemu-img here: it fails, and the server is as it was
        let until = Instant::now() + Duration::from_secs(20);
        while !cfg.state.join("images").join(&newest).exists() || host::lock(&host).is_busy(id) || !dir.join("root.qcow2").exists() {
            assert!(Instant::now() < until, "still at it");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!((fs::read(dir.join("root.qcow2")).unwrap(), fs::read(dir.join("home.qcow2")).unwrap()), (b"root".to_vec(), b"home".to_vec()));
        // its owner is told why
        while ask(status)["ok"]["rebuildFailed"].is_null() {
            assert!(Instant::now() < until, "never said");
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = fs::remove_dir_all(cfg.state.parent().unwrap());
    }
}
