// The box's computers: what the controller ordered for each, kept on disk,
// and the work each order means. One user from the box's range per
// computer, never shared and freed only when the computer is purged; a NIC
// on each private network it is on; its disks under its own directory; its key root's, copied to
// the computer's tmpfs only while it runs.
//
// The record of orders is behind one lock, held only to check an order and
// to write down what it did: the work itself (starting, stopping, talking to
// the guest) runs outside it, one order at a time per computer, so a slow or
// hostile guest holds up only its own computer.
//
// Root works only in directories that are root's (the disks', the run
// directory) and never opens anything in the one the computer's user owns
// (`Dirs::vm`, its sockets): QEMU and the guest agent are reached by a pipe
// running as that user, and qemu-img runs as that user too.

use crate::computer::{Computer, Os};
use crate::order::{self, Order, Pins};
use crate::qemu::{self, Dirs, Installed};
use crate::{attach, qmp, seed};
use commonty_control_worker::wire::Envelope;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{fchown, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use commonty_storage::time_evidence::{Evidence, Policy};
use std::sync::Arc;

/// The box's settings for computers, from its installed configuration
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(flatten)]
    pub pins: Pins,
    /// the users VMs run as, first and last: the egress rules match them
    pub uids: (u32, u32),
    /// disks, keys, the record of orders
    pub state: PathBuf,
    /// tmpfs: each running computer's key and sockets
    pub run: PathBuf,
    pub qemu: PathBuf,
    pub qemu_img: PathBuf,
    /// one <os>.qcow2 per OS this box offers
    pub images: PathBuf,
    pub nested: bool,
    /// the box's private network service's attach socket
    /// (commonty_network::vm), whose group is this service's
    pub attach: PathBuf,
    pub systemd_run: PathBuf,
    pub systemctl: PathBuf,
    pub mkfs_fat: PathBuf,
    pub mcopy: PathBuf,
    /// what this box gives computers at once
    pub cpu_millis: u64,
    pub memory: u64,
    /// the signed-time operators a closed account's purge goes by; none:
    /// the pinned public ones (tests set stand-ins)
    #[serde(default)]
    pub time_policy: Option<Policy>,
    /// the group whose members hand orders on (the control agent's): the
    /// orders socket is root's alone without one
    #[serde(default)]
    pub orders_gid: Option<u32>,
    /// the group whose members may ask what a computer is doing now (the
    /// network service's, which lets only the owner's devices ask): no
    /// `now.sock` without one
    #[serde(default)]
    pub now_gid: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Record {
    pub settings: Computer,
    pub user: String,
    pub ssh_keys: Vec<String>,
    pub uid: u32,
    /// its system disk's, counted up by each rebuild: the seed's instance
    pub generation: u64,
    /// the image its system disk was made from, kept by the box
    pub backing: PathBuf,
    /// the owner's word: running, or stopped
    pub running: bool,
    pub saves: u64,
    /// in Trash since
    pub trashed: Option<u64>,
    /// what happened to it lately, newest last (now.rs)
    #[serde(default)]
    pub events: Vec<crate::now::Event>,
    /// a game server its runner stopped when nobody played (games.rs): the
    /// VM is off, the owner's word still running, and a join wakes it
    #[serde(default)]
    pub asleep: bool,
    /// a game server whose game was stopped by a person (commonty-games-box):
    /// it stays stopped when the VM or the box boots again, until a game
    /// start or the owner's next start or stop
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    /// its owner closed their account: when this box first heard, by signed
    /// time (the operators' latest upper bound), for the purge
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closing_start: Option<u64>,
    /// a game server on its way to another box, or from one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moving: Option<Moving>,
}

/// Where a game server is between two boxes (games.md, Moving a server)
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Moving {
    /// shut down here, its world taken out: never started before a `stay`
    Leaving,
    /// it runs with its game stopped, waiting for its world
    Arriving,
    /// its world is whole here: its next start makes it the server
    Arrived,
}

/// A game server's game stopped and its world copied out of the running VM,
/// beside its disks, within the time given (commonty-games-box)
pub type TakeFn = Arc<dyn Fn(&Config, &Record, Duration) -> Result<(), String> + Send + Sync>;

/// how long a stop may take over the world's copy, and a move: the control
/// agent waits ten minutes for an order
const TAKE_AT_STOP: Duration = Duration::from_secs(240);
const TAKE_TO_LEAVE: Duration = Duration::from_secs(420);

/// Where signed time comes from: the pinned Roughtime operators, or a
/// stand-in in tests
pub type TimeFn = Arc<dyn Fn(&Policy, &[u8; 32]) -> std::io::Result<Evidence> + Send + Sync>;

fn roughtime() -> TimeFn {
    Arc::new(|p: &Policy, n: &[u8; 32]| commonty_storage::time_evidence::collect(p, n))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub epoch: u64,
    pub sequence: u64,
    pub computers: BTreeMap<String, Record>,
    /// the boot and the system the computers were last started under, so a
    /// start after the box came back says whether it was updated
    #[serde(default)]
    pub boot: String,
    #[serde(default)]
    pub system: String,
}

/// The lowest user of the range that no computer holds, trashed ones
/// included (their files are still that user's)
pub fn free_uid(range: (u32, u32), held: impl Iterator<Item = u32>) -> Option<u32> {
    let held: std::collections::BTreeSet<u32> = held.collect();
    (range.0..=range.1).find(|u| !held.contains(u))
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn run(mut c: Command) -> Result<String, String> {
    let o = c.output().map_err(|e| format!("{}: {e}", c.get_program().to_string_lossy()))?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).into_owned())
    } else {
        let name = Path::new(c.get_program()).file_name().unwrap_or_default().to_string_lossy().into_owned();
        let why = if o.stderr.is_empty() { &o.stdout } else { &o.stderr };
        Err(format!("{name}: {}", String::from_utf8_lossy(why).trim().chars().take(400).collect::<String>()))
    }
}

/// A new file, never through a link and never over one already there,
/// given to `uid` by its descriptor
pub fn create_file(path: &Path, bytes: &[u8], uid: u32, mode: u32) -> Result<(), String> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(bytes).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
    give(&f, uid)?;
    f.set_permissions(fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())
}

/// Hands a file or folder to `uid`. The service's own are its own already: a
/// chown to its uid as a group is refused where its group is another (a build
/// sandbox's)
fn give(f: &fs::File, uid: u32) -> Result<(), String> {
    if uid != own_uid() {
        fchown(f, Some(uid), Some(uid)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Written whole or not at all, by way of a new file beside it
pub fn replace_file(path: &Path, bytes: &[u8], uid: u32, mode: u32) -> Result<(), String> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    create_file(&tmp, bytes, uid, mode)?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// A directory of root's: made if missing, and refused if what is there is
/// a link, not a directory, or someone else's
pub fn root_dir(path: &Path, mode: u32) -> Result<(), String> {
    match fs::create_dir(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("{}: {e}", path.display())),
    }
    let m = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !m.file_type().is_dir() || m.uid() != own_uid() {
        return Err(format!("{} is not root's directory", path.display()));
    }
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())
}

/// The service's own user: root on a box (a test runs as itself)
pub fn own_uid() -> u32 {
    fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0)
}

/// A regular file, not a link or anything else
fn regular(path: &Path) -> Result<(), String> {
    let m = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !m.file_type().is_file() {
        return Err(format!("{} is not a plain file", path.display()));
    }
    Ok(())
}

/// What a disk's qemu-img info must say: no external data file, and the
/// backing file the box made it with (or none)
pub fn disk_ok(info: &str, backing: Option<&Path>) -> Result<(), String> {
    let v: Value = serde_json::from_str(info).map_err(|_| "qemu-img info: not JSON".to_string())?;
    if v["format"] != "qcow2" {
        return Err("a disk that is not qcow2".into());
    }
    if !v["format-specific"]["data"]["data-file"].is_null() {
        return Err("a disk with an external data file".into());
    }
    let named = v["full-backing-filename"].as_str().or(v["backing-filename"].as_str());
    match (named, backing) {
        (None, None) => Ok(()),
        (Some(n), Some(b)) if Path::new(n) == b => Ok(()),
        _ => Err("a disk whose backing file is not the one the box gave it".into()),
    }
}

/// One order's work, done outside the record's lock: what it knew of the
/// computer when it began, and what it reserved
pub struct Job {
    pub config: Config,
    pub order: Order,
    pub record: Option<Record>,
    /// for a new computer: its user, reserved
    pub uid: Option<u32>,
    /// a stop that puts a game server to sleep, not its owner's
    pub sleep: bool,
    pub time: TimeFn,
    pub take: Option<TakeFn>,
}

impl Job {
    /// The game server this job stops on its owner's word, if it does: the
    /// one stop whose players may be given a moment first
    pub fn stopping_game(&self) -> Option<&Record> {
        let r = self.record.as_ref()?;
        (matches!(self.order, Order::Stop { .. }) && !self.sleep && r.settings.os == Os::Games && r.running && !r.asleep).then_some(r)
    }
}

/// What a finished job does to the record
// one at a time, handed straight to the record
#[allow(clippy::large_enum_variant)]
pub enum Change {
    Set(Record),
    Remove,
}

pub struct Host {
    pub config: Config,
    pub state: State,
    /// computers an order is working on: the user and room it reserved
    busy: BTreeMap<String, (Option<u32>, u64, u64)>,
    time: TimeFn,
    take_world: Option<TakeFn>,
}

impl Host {
    pub fn open(config: Config) -> Result<Host, String> {
        if config.uids.0 == 0 || config.uids.1 < config.uids.0 {
            return Err("the computers' users: a range above root".into());
        }
        root_dir(&config.state, 0o711)?;
        for d in ["computers", "trash", "images"] {
            root_dir(&config.state.join(d), 0o711)?;
        }
        root_dir(&config.state.join("keys"), 0o700)?;
        root_dir(&config.run, 0o711)?;
        // image copies a power cut left half made: no job is making one now
        for e in fs::read_dir(config.state.join("images")).map_err(|e| e.to_string())?.flatten() {
            if e.path().extension().is_some_and(|x| x.to_string_lossy().starts_with("part")) {
                let _ = fs::remove_file(e.path());
            }
        }
        let state = match fs::read(config.state.join("state.json")) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("state.json: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(e) => return Err(e.to_string()),
        };
        Ok(Host { config, state, busy: BTreeMap::new(), time: roughtime(), take_world: None })
    }

    /// signed time from elsewhere than the pinned operators (tests)
    pub fn with_time(mut self, time: TimeFn) -> Host {
        self.time = time;
        self
    }

    /// how a game server's world is copied out before its VM goes off
    pub fn with_take(mut self, take: TakeFn) -> Host {
        self.take_world = Some(take);
        self
    }

    fn save(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&self.state).map_err(|e| e.to_string())?;
        replace_file(&self.config.state.join("state.json"), &bytes, own_uid(), 0o600)
    }

    /// A computer's record as a job has made it so far, on the disk when this
    /// returns: what the job does next may count on it after a power cut
    pub fn keep(&mut self, r: Record) -> Result<(), String> {
        let id = r.settings.id.clone();
        let old = self.state.computers.insert(id.clone(), r);
        let kept = self.save().and_then(|_| synced(&self.config.state));
        if let (Err(_), Some(old)) = (&kept, old) {
            self.state.computers.insert(id, old);
            let _ = self.save();
        }
        kept
    }

    /// An envelope from the controller, taken once: its sequence is kept
    /// before the work starts, so a crash midway never takes it again
    pub fn take(&mut self, envelope: &Envelope) -> Result<Job, String> {
        let pins = &self.config.pins;
        let last = if self.state.epoch == pins.controller_epoch { self.state.sequence } else { 0 };
        let order = order::verify(pins, envelope, last, now())?;
        self.state.epoch = pins.controller_epoch;
        self.state.sequence = envelope.sequence;
        // the owner's start or stop of the server lets its game's stop go; the
        // box's own starts (its boot, a wake) come through begin alone
        if let Order::Start { id } | Order::Stop { id } = &order {
            if let Some(r) = self.state.computers.get_mut(id) {
                r.held = false;
            }
        }
        self.save()?;
        self.begin(order)
    }

    /// A game server's game held stopped, or let go
    pub fn hold(&mut self, id: &str, held: bool) -> Result<(), String> {
        match self.state.computers.get_mut(id) {
            Some(r) if r.held != held => r.held = held,
            _ => return Ok(()),
        }
        self.save()
    }

    /// An order the controller signed for this box that was taken here
    /// already: its agent asks what came of it from the status instead
    pub fn stale(&self, envelope: &Envelope) -> bool {
        let pins = &self.config.pins;
        self.state.epoch == pins.controller_epoch
            && envelope.sequence <= self.state.sequence
            && order::verify(pins, envelope, 0, now()).is_ok()
    }

    /// Check an order against the record and reserve what it needs
    pub fn begin(&mut self, order: Order) -> Result<Job, String> {
        let id = order.id().to_string();
        if self.busy.contains_key(&id) {
            return Err("that computer is busy with an earlier order".into());
        }
        let record = self.state.computers.get(&id).cloned();
        let mut uid = None;
        let mut room = (0, 0);
        match (&order, &record) {
            (Order::Create { settings, .. }, None) => {
                if settings.nested && !self.config.nested {
                    return Err("this box offers no nested virtualisation".into());
                }
                let held = self.state.computers.values().map(|r| r.uid).chain(self.busy.values().filter_map(|b| b.0));
                uid = Some(free_uid(self.config.uids, held).ok_or("every computer user of this box is taken")?);
            }
            (Order::Create { .. }, Some(_)) => return Err("that computer is already on this box".into()),
            (_, None) => return Err(format!("no computer {id} on this box")),
            (Order::Restore { .. } | Order::Purge { .. }, Some(r)) if r.trashed.is_none() => {
                return Err("that computer is not in Trash".into())
            }
            (Order::Restore { .. } | Order::Purge { .. }, Some(_)) => {}
            // a close's Trash for one there already: the box only notes when
            (Order::Delete { closing: true, .. }, Some(_)) => {}
            (_, Some(r)) if r.trashed.is_some() => return Err("that computer is in Trash".into()),
            (Order::Start { .. }, Some(r)) if r.moving == Some(Moving::Leaving) => {
                return Err("that server is moving to another box".into());
            }
            (Order::Stay { .. }, Some(_)) => {}
            (Order::Leave { .. }, Some(r)) if r.settings.os != Os::Games || matches!(r.moving, Some(Moving::Arriving | Moving::Arrived)) => {
                return Err("only a game server at home here moves".into());
            }
            (Order::Discard { .. }, Some(r)) if !matches!(r.moving, Some(Moving::Arriving | Moving::Arrived)) => {
                return Err("that server did not arrive here from another box".into());
            }
            (Order::Resize { .. } | Order::Rebuild { .. } | Order::SaveNow { .. }, Some(r)) if r.moving.is_some() => {
                return Err("that server is moving to another box".into());
            }
            // one that is off with its world inside starts once more to have
            // it taken out
            (Order::Start { .. } | Order::Leave { .. }, Some(r)) if matches!(order, Order::Start { .. }) || !(r.running || crate::games::all_out(&dirs(&self.config, &id).disks)?) => {
                // what the owners want running, and what is starting, fits
                let (cpu, mem) = self
                    .state
                    .computers
                    .values()
                    .filter(|o| o.settings.id != id && o.trashed.is_none() && o.running)
                    .map(|o| o.settings.needs())
                    .fold((0u64, 0u64), |(c, m), n| (c + n.cpu_millis, m + n.memory));
                let (bc, bm) = self.busy.values().fold((0, 0), |(c, m), b| (c + b.1, m + b.2));
                let need = r.settings.needs();
                if cpu + bc + need.cpu_millis > self.config.cpu_millis || mem + bm + need.memory > self.config.memory {
                    return Err("this box has no room for it now".into());
                }
                room = (need.cpu_millis, need.memory);
            }
            (Order::Resize { settings }, Some(r)) => {
                r.settings.resize(settings)?;
                if settings.nested && !self.config.nested {
                    return Err("this box offers no nested virtualisation".into());
                }
            }
            _ => {}
        }
        self.busy.insert(id, (uid, room.0, room.1));
        Ok(Job { config: self.config.clone(), order, record, uid, sleep: false, time: self.time.clone(), take: self.take_world.clone() })
    }

    /// A stop that is not carried out yet, written down as ordered before it
    /// is answered: should the box's service end in between, `left_on` finds
    /// it. Its room stays taken until the job is done
    pub fn stop_ordered(&mut self, id: &str) -> Result<(), String> {
        let Some(r) = self.state.computers.get_mut(id) else { return Ok(()) };
        r.running = false;
        let need = r.settings.needs();
        if let Some(b) = self.busy.get_mut(id) {
            (b.1, b.2) = (need.cpu_millis, need.memory);
        }
        self.save()
    }

    /// The computers ordered stopped that `on` still finds running
    pub fn left_on(&self, on: impl Fn(&str) -> bool) -> Vec<String> {
        self.state.computers.iter().filter(|(_, r)| !r.running && !r.asleep && r.trashed.is_none()).map(|(id, _)| id.clone()).filter(|id| on(id)).collect()
    }

    /// What the job did, written down with what happened (`what`, the
    /// order's event, or a failure); the computer free for its next order
    pub fn finish(&mut self, id: &str, what: Option<&str>, done: Result<(Change, Value), String>) -> Result<Value, String> {
        self.busy.remove(id);
        let (change, answer) = match done {
            Ok(d) => d,
            Err(e) => {
                if let Some(r) = self.state.computers.get_mut(id) {
                    crate::now::push(r, "failed", Some(e.clone()));
                    let _ = self.save();
                }
                return Err(e);
            }
        };
        match change {
            Change::Set(mut r) => {
                // a start of one already running changed nothing
                if let Some(w) = what.filter(|_| answer["already"] != true) {
                    crate::now::push(&mut r, w, None);
                }
                self.state.computers.insert(id.to_string(), r);
            }
            Change::Remove => {
                self.state.computers.remove(id);
            }
        }
        self.save()?;
        Ok(answer)
    }

    /// The computers the owners left running, to start after the box does
    /// Running computers, not busy with an order, whose image is behind:
    /// each id, user and what it is told
    pub fn to_tell(&self) -> Vec<(String, u32, Value)> {
        self.state
            .computers
            .values()
            .filter(|r| r.running && r.trashed.is_none() && !self.busy.contains_key(&r.settings.id))
            .filter(|r| running(&self.config, &r.settings.id) && behind(&self.config.images, r))
            .map(|r| (r.settings.id.clone(), r.uid, notice(r)))
            .collect()
    }

    /// asleep game servers wait for a player to wake them
    pub fn wanted(&self) -> Vec<String> {
        self.state.computers.values().filter(|r| r.running && !r.asleep && r.trashed.is_none()).map(|r| r.settings.id.clone()).collect()
    }

    /// Whether an order is working on the computer now
    pub fn is_busy(&self, id: &str) -> bool {
        self.busy.contains_key(id)
    }

    /// What a start of the computers left running is, after the box or
    /// this service came back: `box-updated` when the box booted into
    /// another system, `box-restarted` when it booted again, otherwise
    /// a plain start. The boot and system are kept for the next time
    pub fn came_back(&mut self, boot: &str, system: &str) -> &'static str {
        let what = match (self.state.boot.as_str(), self.state.system.as_str()) {
            ("", _) => "started",
            (b, _) if b == boot => "started",
            (_, s) if s != system => "box-updated",
            _ => "box-restarted",
        };
        self.state.boot = boot.to_string();
        self.state.system = system.to_string();
        let _ = self.save();
        what
    }

    /// The user a computer runs as, for the box's way into it
    pub fn uid(&self, id: &str) -> Option<u32> {
        self.state.computers.get(id).map(|r| r.uid)
    }

    /// What the box holds, for its owner and the controller: nothing secret
    pub fn status(&self) -> Value {
        let list: Vec<Value> = self
            .state
            .computers
            .values()
            .map(|r| {
                json!({
                    "id": r.settings.id,
                    "os": r.settings.os,
                    "running": r.trashed.is_none() && running(&self.config, &r.settings.id),
                    "wanted": r.running,
                    "asleep": r.asleep,
                    "moving": r.moving,
                    "trashed": r.trashed,
                    "generation": r.generation,
                    "saves": r.saves,
                    "uid": r.uid,
                    "busy": self.busy.contains_key(&r.settings.id),
                    "newerImage": behind(&self.config.images, r),
                })
            })
            .collect();
        json!({"computers": list, "sequence": self.state.sequence})
    }
}

/// The tag of the OS image the box offers now (its file's real path,
/// digested), as a system disk's copy of it is named: `<os>-<tag>.qcow2`
pub fn image_tag(images: &Path, os: Os) -> Option<String> {
    let real = fs::canonicalize(images.join(format!("{}.qcow2", os.label()))).ok()?;
    Some(commonty_control_worker::wire::digest(real.to_string_lossy().as_bytes())[..16].to_string())
}

/// Whether the box has a newer image of a computer's OS than its system
/// disk was made from (docs/design/images.md, Computers): never put on by
/// itself, only told
pub fn behind(images: &Path, r: &Record) -> bool {
    let Some(now) = image_tag(images, r.settings.os) else { return false };
    r.backing.file_name().and_then(|n| n.to_str()) != Some(&format!("{}-{now}.qcow2", r.settings.os.label()))
}

/// What a computer is told of its image: `/run/commonty-image.json` in the
/// guest, which its login message reads
pub const NOTICE: &str = "/run/commonty-image.json";

/// The running computers told so, in the service's run directory, for the
/// control agent
pub const BEHIND: &str = "behind.json";

pub fn notice(r: &Record) -> Value {
    json!({ "image": format!("commonty/{}", r.settings.os.label()), "newer": true,
        "how": "Reset system, keep my files, in the app's Computers page" })
}

pub fn lock(host: &std::sync::Mutex<Host>) -> std::sync::MutexGuard<'_, Host> {
    host.lock().unwrap_or_else(|p| p.into_inner())
}

/// One order, start to end: checked and reserved under the lock, worked
/// outside it, written down under it again, called `what` when it worked
/// if not the order's own event
pub fn work_as(host: &std::sync::Mutex<Host>, what: Option<&'static str>, begin: impl FnOnce(&mut Host) -> Result<Job, String>) -> Result<Value, String> {
    let job = begin(&mut lock(host))?;
    let id = job.order.id().to_string();
    let what = what.or_else(|| crate::now::event_of(job.order.verb()));
    let done = job.run(&|r| lock(host).keep(r));
    lock(host).finish(&id, what, done)
}

pub fn dirs(c: &Config, id: &str) -> Dirs {
    Dirs { disks: c.state.join("computers").join(id), run: c.run.join(id) }
}

fn unit(id: &str) -> String {
    format!("commonty-computer-{id}")
}

pub fn running(c: &Config, id: &str) -> bool {
    Command::new(&c.systemctl).args(["is-active", "--quiet", &format!("{}.service", unit(id))]).status().is_ok_and(|s| s.success())
}

fn wait_for(path: &Path, secs: u64) -> Result<(), String> {
    let until = Instant::now() + Duration::from_secs(secs);
    while fs::symlink_metadata(path).is_err() {
        if Instant::now() > until {
            return Err(format!("{} never appeared", path.file_name().unwrap_or_default().to_string_lossy()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

impl Job {
    fn installed(&self) -> Installed {
        let c = &self.config;
        Installed { qemu: c.qemu.clone(), qemu_img: c.qemu_img.clone(), images: c.images.clone(), nested: c.nested }
    }

    fn id(&self) -> &str {
        self.order.id()
    }

    fn dirs(&self) -> Dirs {
        dirs(&self.config, self.id())
    }

    fn key(&self) -> PathBuf {
        self.config.state.join("keys").join(self.id())
    }

    fn running(&self) -> bool {
        running(&self.config, self.id())
    }

    fn known(&self) -> Result<Record, String> {
        self.record.clone().ok_or_else(|| "no such computer".to_string())
    }

    /// signed time now, for a fresh challenge of this box's own making
    fn signed(&self) -> Result<commonty_storage::time_evidence::Bounds, String> {
        let policy = self.config.time_policy.clone().unwrap_or_else(Policy::public_default);
        let nonce = commonty_storage::crypto::random_bytes::<32>().map_err(|_| "no randomness for a time challenge".to_string())?;
        let e = (self.time)(&policy, &nonce).map_err(|e| format!("no signed time: {e}"))?;
        commonty_storage::time_evidence::verify(&policy, &nonce, &e).map_err(|e| format!("signed time does not check: {e}"))
    }

    /// The work, outside the record's lock; `keep` writes the record down
    /// midway (`Host::keep`)
    pub fn run(&self, keep: &dyn Fn(Record) -> Result<(), String>) -> Result<(Change, Value), String> {
        match &self.order {
            Order::Create { settings, user, ssh_keys, arriving } => self.create(settings, user, ssh_keys, *arriving),
            Order::Start { .. } => self.start(self.known()?),
            Order::Stop { .. } => {
                let mut r = self.known()?;
                if let Some(take) = self.take.as_ref().filter(|_| r.settings.os == Os::Games && !self.sleep && r.moving.is_none() && self.running()) {
                    if let Err(e) = take(&self.config, &r, TAKE_AT_STOP) {
                        eprintln!("{}: its world was not copied out at its stop: {e}", self.id());
                    }
                }
                self.shut_down(&r, 90);
                // asleep, it still counts as running for the box's room
                r.running = self.sleep;
                r.asleep = self.sleep;
                Ok((Change::Set(r), json!({"stopped": self.id(), "asleep": self.sleep})))
            }
            Order::SaveNow { .. } => self.save_now(self.known()?),
            Order::Resize { settings } => self.resize(self.known()?, settings),
            Order::Rebuild { os, wipe, .. } => self.rebuild(self.known()?, *os, *wipe, keep),
            Order::Delete { closing, .. } => {
                let mut r = self.known()?;
                // a close: its start by signed time first, or nothing moves
                // (the controller asks again)
                if *closing {
                    r.closing_start = Some(self.signed()?.upper);
                }
                if r.trashed.is_none() {
                    self.shut_down(&r, 90);
                    moved(&self.dirs().disks, &self.config.state.join("trash").join(self.id()))?;
                    r.running = false;
                    r.asleep = false;
                    r.trashed = Some(now());
                }
                if r.moving != Some(Moving::Leaving) {
                    r.moving = None;
                }
                Ok((Change::Set(r), json!({"trashed": self.id()})))
            }
            Order::Restore { .. } => {
                let mut r = self.known()?;
                moved(&self.config.state.join("trash").join(self.id()), &self.dirs().disks)?;
                r.trashed = None;
                r.closing_start = None;
                Ok((Change::Set(r), json!({"restored": self.id()})))
            }
            Order::Purge { closed, .. } => {
                // a closed account's: only 90 days of signed time past when
                // this box heard of the close, never by its own clock
                if *closed {
                    let start = self.known()?.closing_start.ok_or("this box never heard of the close: it purges nothing")?;
                    let now = self.signed()?;
                    if now.lower < start.saturating_add(commonty_accounts_worker::closing::CLOSE_SECONDS) {
                        return Err("signed time is not 90 days past the close yet".into());
                    }
                }
                self.halt();
                self.still()?;
                // both places: a restore cut short before the record was
                // written left the disks back among the computers
                gone(fs::remove_dir_all(self.config.state.join("trash").join(self.id())))?;
                gone(fs::remove_dir_all(self.dirs().disks))?;
                gone(fs::remove_file(self.key()))?;
                Ok((Change::Remove, json!({"purged": self.id()})))
            }
            Order::Leave { .. } => self.leave(self.known()?, keep),
            Order::Stay { .. } => {
                let mut r = self.known()?;
                if r.moving == Some(Moving::Leaving) {
                    r.moving = None;
                }
                Ok((Change::Set(r), json!({"stays": self.id()})))
            }
            Order::Arrive { settings } => self.arrive(self.known()?, settings),
            Order::Discard { .. } => {
                self.halt();
                self.still()?;
                gone(fs::remove_dir_all(self.dirs().disks))?;
                gone(fs::remove_file(self.key()))?;
                Ok((Change::Remove, json!({"discarded": self.id()})))
            }
        }
    }

    /// The OS image, copied once into the box's own images: a system disk
    /// names its backing file by path, so it must outlive any OS release
    fn backing(&self, os: Os) -> Result<PathBuf, String> {
        let from = self.config.images.join(format!("{}.qcow2", os.label()));
        let real = fs::canonicalize(&from).map_err(|_| format!("this box has no {} image", os.label()))?;
        let tag = image_tag(&self.config.images, os).ok_or_else(|| format!("this box has no {} image", os.label()))?;
        let to = self.config.state.join("images").join(format!("{}-{tag}.qcow2", os.label()));
        if fs::symlink_metadata(&to).is_err() {
            let tmp = to.with_extension(format!("part{}", self.id()));
            let _ = fs::remove_file(&tmp);
            let need = fs::metadata(&real).map_err(|e| e.to_string())?.len();
            if free(&self.config.state)? < need.saturating_add(ROOM_LEFT) {
                return Err(format!("this box has no room for the {} image: it needs {} MiB", os.label(), (need + ROOM_LEFT) >> 20));
            }
            // whole on the disk before it has its name: every system disk made
            // from it reads it for as long as it lives
            let copied = fs::copy(&real, &tmp)
                .and_then(|_| fs::set_permissions(&tmp, fs::Permissions::from_mode(0o444)))
                .and_then(|_| fs::File::open(&tmp)?.sync_all())
                .and_then(|_| fs::rename(&tmp, &to));
            if let Err(e) = copied {
                let _ = fs::remove_file(&tmp);
                return Err(format!("copying the {} image: {e}", os.label()));
            }
            synced(&self.config.state.join("images"))?;
        }
        Ok(to)
    }

    /// Every unit of the computer stopped (QEMU, any
    /// qemu-img), then its key and sockets wiped
    fn halt(&self) {
        let u = unit(self.id());
        for name in [format!("{u}.service"), format!("{u}-img.service")] {
            let _ = Command::new(&self.config.systemctl).args(["stop", &name]).status();
        }
        // std's remove_dir_all never follows a link it finds inside
        let _ = fs::remove_dir_all(self.dirs().run);
    }

    /// An error while a unit of the computer runs, or when that cannot be
    /// asked: nothing of it may be removed
    fn still(&self) -> Result<(), String> {
        let u = unit(self.id());
        for name in [format!("{u}.service"), format!("{u}-img.service")] {
            let active = Command::new(&self.config.systemctl).args(["is-active", "--quiet", &name]).status().map_err(|e| format!("asking whether {name} runs: {e}"))?;
            if active.success() {
                return Err(format!("{name} still runs: nothing removed"));
            }
        }
        Ok(())
    }

    /// The run directory made afresh, every unit of the computer stopped
    /// first: root's, with the disk key readable by the computer's user
    /// only, and `vm`, the one directory that user owns. `generation`: the
    /// record's, which says which system disk is the computer's
    fn stage(&self, uid: u32, generation: u64) -> Result<Dirs, String> {
        self.halt();
        let d = self.dirs();
        // still set aside: a rebuild that never ended. Before its record was
        // written the new system disk may be half made, and the one set aside
        // is the computer's; after it the new one is, and the old one goes.
        // One without a generation is a release's that wrote the record last
        for g in std::iter::once(None).chain(aside(&d)?.into_iter().map(Some)) {
            let old = set_aside(&d, g);
            if fs::symlink_metadata(&old).is_err() {
                continue;
            }
            if g.is_some_and(|g| g < generation) {
                fs::remove_file(&old).map_err(|e| e.to_string())?;
            } else {
                fs::rename(&old, d.root()).map_err(|e| e.to_string())?;
            }
        }
        root_dir(&d.run, 0o711)?;
        let key = fs::read(self.key()).map_err(|e| format!("the disk key: {e}"))?;
        create_file(&d.key(), &key, uid, 0o400)?;
        fs::create_dir(d.vm()).map_err(|e| e.to_string())?;
        let vm = fs::File::open(d.vm()).map_err(|e| e.to_string())?;
        give(&vm, uid)?;
        vm.set_permissions(fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
        Ok(d)
    }

    /// qemu-img, as the computer's user, confined like its QEMU
    fn img(&self, uid: u32, c: &Computer, d: &Dirs, cmd: Command) -> Result<String, String> {
        run(Installed::unit(&self.config.systemd_run, &format!("{}-img", unit(self.id())), uid, c, d, &cmd, true)?)
    }

    fn check(&self, uid: u32, r: &Record, d: &Dirs) -> Result<(), String> {
        for (disk, backing) in [(d.root(), Some(r.backing.as_path())), (d.home(), None)] {
            regular(&disk)?;
            disk_ok(&self.img(uid, &r.settings, d, self.installed().info(&disk, d)?)?, backing)?;
        }
        Ok(())
    }

    /// An empty file of root's making for the disk, then filled by qemu-img
    /// as the computer's user
    fn make_root(&self, c: &Computer, backing: &Path, d: &Dirs, uid: u32) -> Result<(), String> {
        create_file(&d.root(), b"", uid, 0o600)?;
        self.img(uid, c, d, self.installed().make_root(c, backing, d)?).map(|_| ())
    }

    fn make_home(&self, c: &Computer, d: &Dirs, uid: u32) -> Result<(), String> {
        create_file(&d.home(), b"", uid, 0o600)?;
        self.img(uid, c, d, self.installed().make_home(c, d)?).map(|_| ())
    }

    /// Off, its world copied out beside its disks, and not started again here:
    /// whatever fails on the way, it is off and whole, and may start
    fn leave(&self, mut r: Record, keep: &dyn Fn(Record) -> Result<(), String>) -> Result<(Change, Value), String> {
        let disks = self.dirs().disks;
        let up = self.running();
        // cut short from here on, the box does not start it by itself
        (r.running, r.asleep) = (false, false);
        keep(r.clone())?;
        let taken = if !up && crate::games::all_out(&disks)? {
            Ok(())
        } else {
            let take = self.take.as_ref().ok_or("this box takes no worlds out")?;
            if !up {
                // its game stays stopped: its runner is told so
                r.moving = Some(Moving::Leaving);
                self.start(r.clone())?;
            }
            take(&self.config, &r, TAKE_TO_LEAVE)
        };
        self.shut_down(&r, 90);
        r.moving = None;
        let out = taken.and_then(|_| match crate::games::all_out(&disks)? {
            true => Ok(()),
            false => Err("its world did not come out whole".into()),
        });
        if let Err(e) = out {
            keep(r)?;
            return Err(e);
        }
        r.moving = Some(Moving::Leaving);
        Ok((Change::Set(r), json!({"leaving": self.id()})))
    }

    /// The server it is from now on, once it has read its whole world back.
    /// One that has arrived already answers the same
    fn arrive(&self, mut r: Record, to: &Computer) -> Result<(Change, Value), String> {
        if r.moving == Some(Moving::Arriving) {
            if !self.dirs().disks.join(crate::games::ARRIVED).is_file() {
                return Err("its world has not come whole".into());
            }
            r.settings.arrives(to)?;
            self.shut_down(&r, 90);
            r.settings = to.clone();
            r.running = false;
            r.moving = Some(Moving::Arrived);
        } else if r.settings != *to {
            return Err("another server is here by that id".into());
        }
        Ok((Change::Set(r), json!({"arrived": self.id()})))
    }

    fn create(&self, c: &Computer, user: &str, ssh_keys: &[String], arriving: bool) -> Result<(Change, Value), String> {
        let uid = self.uid.ok_or("no user reserved")?;
        let backing = self.backing(c.os)?;
        let mut key = [0u8; 32];
        fs::File::open("/dev/urandom")
            .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut key))
            .map_err(|e| format!("random: {e}"))?;
        replace_file(&self.key(), hex::encode(key).as_bytes(), own_uid(), 0o600)?;
        let made = (|| {
            let d = self.stage(uid, 1)?;
            root_dir(&d.disks, 0o711)?;
            self.make_root(c, &backing, &d, uid)?;
            self.make_home(c, &d, uid)
        })();
        self.halt();
        if let Err(e) = made {
            let _ = fs::remove_dir_all(self.dirs().disks);
            let _ = fs::remove_file(self.key());
            return Err(e);
        }
        let r = Record {
            settings: c.clone(),
            user: user.into(),
            ssh_keys: ssh_keys.to_vec(),
            uid,
            generation: 1,
            backing,
            running: false,
            saves: 0,
            trashed: None,
            events: vec![],
            asleep: false,
            held: false,
            closing_start: None,
            moving: arriving.then_some(Moving::Arriving),
        };
        Ok((Change::Set(r), json!({"created": c.id, "uid": uid})))
    }

    /// The seed made in a directory only root reaches, then moved in whole
    fn seed(&self, r: &Record, d: &Dirs, nets: &[attach::Settings]) -> Result<(), String> {
        let s = seed::seed(&r.settings, r.generation, &r.user, &r.ssh_keys, nets);
        let tmp = d.run.join("seed.tmp");
        root_dir(&tmp, 0o700)?;
        for (name, text) in [("meta-data", &s.meta_data), ("user-data", &s.user_data), ("network-config", &s.network_config)] {
            create_file(&tmp.join(name), text.as_bytes(), own_uid(), 0o600)?;
        }
        let img = tmp.join("seed.img");
        let mut mk = Command::new(&self.config.mkfs_fat);
        mk.env_clear().args(["-C", "-n", "CIDATA"]).arg(&img).arg("1024");
        run(mk)?;
        for name in ["meta-data", "user-data", "network-config"] {
            let mut cp = Command::new(&self.config.mcopy);
            cp.env_clear().env("MTOOLS_SKIP_CHECK", "1").arg("-i").arg(&img).arg(tmp.join(name)).arg(format!("::{name}"));
            run(cp)?;
        }
        let f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&img).map_err(|e| e.to_string())?;
        give(&f, r.uid)?;
        f.set_permissions(fs::Permissions::from_mode(0o400)).map_err(|e| e.to_string())?;
        fs::rename(&img, d.seed()).map_err(|e| e.to_string())?;
        fs::remove_dir_all(&tmp).map_err(|e| e.to_string())
    }

    fn start(&self, mut r: Record) -> Result<(Change, Value), String> {
        if self.running() {
            r.running = true;
            return Ok((Change::Set(r), json!({"running": self.id(), "already": true})));
        }
        let started = (|| {
            // its world may change from here on
            crate::games::forget_copy(&self.dirs().disks)?;
            let d = self.stage(r.uid, r.generation)?;
            self.check(r.uid, &r, &d)?;
            // its place on each private network, from the box's network
            // service: the settings go in the seed, the links into QEMU
            let mut links = Vec::new();
            for n in &r.settings.networks {
                links.push(attach::request(&self.config.attach, n)?);
            }
            let nets: Vec<attach::Settings> = links.iter().map(|(s, _)| s.clone()).collect();
            self.seed(&r, &d, &nets)?;
            let u = unit(self.id());
            let sd = &self.config.systemd_run;
            run(Installed::unit(sd, &u, r.uid, &r.settings, &d, &self.installed().launch(&r.settings, &d)?, false)?)?;
            wait_for(&d.qmp(), 20)?;
            let links = links.into_iter().map(|(set, fd)| (set.mac, fd)).collect();
            qmp::start(&d.qmp(), r.uid, links, Duration::from_secs(60))
        })();
        if let Err(e) = started {
            self.halt();
            return Err(e);
        }
        r.running = true;
        r.asleep = false;
        if r.moving == Some(Moving::Arrived) {
            r.moving = None;
        }
        Ok((Change::Set(r), json!({"running": self.id()})))
    }

    /// Asked to shut down; stopped outright if it has not in `secs`
    fn shut_down(&self, r: &Record, secs: u64) {
        if self.running() {
            let asked = qmp::qmp(&self.dirs().qmp(), r.uid, Duration::from_secs(10)).and_then(|mut q| q.ask(r#"{"execute":"system_powerdown"}"#));
            if let Err(e) = asked {
                eprintln!("{}: not asked to shut down: {e}", self.id());
            }
            let until = Instant::now() + Duration::from_secs(secs);
            while self.running() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        self.halt();
    }

    /// The guest's filesystems frozen through its agent, each disk's changed
    /// parts marked by a new dirty bitmap, then thawed, whatever happened
    fn save_now(&self, mut r: Record) -> Result<(Change, Value), String> {
        if !self.running() {
            return Err("a stopped computer is already saved".into());
        }
        let n = r.saves + 1;
        let d = self.dirs();
        let mut agent = qmp::agent(&d.agent(), r.uid, Duration::from_secs(60))?;
        let steps = qemu::save_now(n);
        if let Err(e) = agent.ask(&steps[0].1) {
            // a freeze that failed or timed out may have frozen some
            // filesystems: thawed on a fresh line, as its line may be gone
            drop(agent);
            let _ = qmp::agent(&d.agent(), r.uid, Duration::from_secs(30)).and_then(|mut a| a.ask(&steps[2].1));
            return Err(format!("freezing the guest's filesystems: {e}"));
        }
        let marked = qmp::qmp(&d.qmp(), r.uid, Duration::from_secs(30)).and_then(|mut q| q.ask(&steps[1].1)).map_err(|e| format!("marking the changed blocks: {e}"));
        let thawed = agent.ask(&steps[2].1).map_err(|e| format!("thawing the guest's filesystems: {e}"));
        marked?;
        thawed?;
        r.saves = n;
        Ok((Change::Set(r), json!({"saved": self.id(), "save": n})))
    }

    fn resize(&self, mut r: Record, to: &Computer) -> Result<(Change, Value), String> {
        if self.running() {
            // disks grow at once; cores and memory at the next start
            let mut q = qmp::qmp(&self.dirs().qmp(), r.uid, Duration::from_secs(30))?;
            for (node, from, size) in [("root", r.settings.root_bytes, to.root_bytes), ("home", r.settings.home_bytes, to.home_bytes)] {
                if size != from {
                    q.ask(&json!({"execute": "block_resize", "arguments": {"node-name": node, "size": size}}).to_string())?;
                }
            }
        } else {
            let d = self.stage(r.uid, r.generation)?;
            let grown = self.check(r.uid, &r, &d).and_then(|_| {
                self.installed().grow(&r.settings, to, &d)?.into_iter().try_for_each(|c| self.img(r.uid, to, &d, c).map(|_| ()))
            });
            self.halt();
            grown?;
        }
        r.settings = to.clone();
        Ok((Change::Set(r), json!({"resized": to.id})))
    }

    /// The new system disk made, the record written down with it, and only
    /// then the old one gone and the computer started: cut short anywhere,
    /// the record names a disk that is there whole (`stage`). What fails
    /// before the record leaves the computer as it was, running if it ran
    fn rebuild(&self, mut r: Record, os: Option<Os>, wipe: bool, keep: &dyn Fn(Record) -> Result<(), String>) -> Result<(Change, Value), String> {
        let before = r.clone();
        // an asleep game server stays asleep, on its new system disk
        let was = r.running && !r.asleep;
        if let Some(os) = os {
            r.settings.os = os;
        }
        // the image first: no room for it, and nothing was touched
        r.backing = self.backing(r.settings.os)?;
        r.generation += 1;
        if r.settings.os != Os::Games {
            r.asleep = false;
        }
        // its owner's word, kept over a start that fails or a power cut
        r.running = was || r.asleep;
        self.shut_down(&before, 90);
        let made = (|| {
            // what the box kept of a game server goes with a wipe, or when it
            // is a game server no more: first, so a removal that fails leaves
            // the computer as it was
            if wipe || r.settings.os != Os::Games {
                crate::games::forget(&self.dirs().disks)?;
            }
            let d = self.stage(before.uid, before.generation)?;
            let old = set_aside(&d, Some(before.generation));
            fs::rename(d.root(), &old).map_err(|e| e.to_string())?;
            let kept = self.make_root(&r.settings, &r.backing, &d, r.uid).and_then(|_| synced(&d.root())).and_then(|_| synced(&d.disks)).and_then(|_| keep(r.clone()));
            if let Err(e) = kept {
                let _ = fs::remove_file(d.root());
                let _ = fs::rename(&old, d.root());
                return Err(e);
            }
            Ok((d, old))
        })();
        let (d, old) = match made {
            Ok(made) => made,
            Err(e) => {
                self.halt();
                if was {
                    self.start(before).map_err(|again| format!("{e}; and not started again: {again}"))?;
                }
                return Err(e);
            }
        };
        let ended = gone(fs::remove_file(&old)).and_then(|_| {
            if wipe {
                gone(fs::remove_file(d.home()))?;
                self.make_home(&r.settings, &d, r.uid)?;
            }
            Ok(())
        });
        self.halt();
        ended?;
        let answer = json!({"rebuilt": self.id(), "kept_home": !wipe});
        if was {
            return self.start(r).map(|(c, _)| (c, answer));
        }
        Ok((Change::Set(r), answer))
    }
}

/// Left free on the box's disk beside an image copied to it: the disks of
/// every computer here grow on it
const ROOM_LEFT: u64 = 1 << 30;

/// What is free on the disk `path` is on
fn free(path: &Path) -> Result<u64, String> {
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
    // SAFETY: a path that ends in a zero, and a struct of plain numbers the
    // call fills in
    let mut v: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut v) } != 0 {
        return Err(format!("{}: {}", path.display(), std::io::Error::last_os_error()));
    }
    Ok((v.f_bavail as u64).saturating_mul(v.f_frsize as u64))
}

/// A file's bytes, or a folder's names, on the disk and not only in memory
fn synced(path: &Path) -> Result<(), String> {
    fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path).and_then(|f| f.sync_all()).map_err(|e| format!("{}: {e}", path.display()))
}

const SET_ASIDE: &str = "root.qcow2.old";

/// The system disk while a rebuild makes a new one, by the generation of
/// the record it belongs to
fn set_aside(d: &Dirs, generation: Option<u64>) -> PathBuf {
    d.disks.join(generation.map_or(SET_ASIDE.to_string(), |g| format!("{SET_ASIDE}-{g}")))
}

/// The generations of the system disks set aside
fn aside(d: &Dirs) -> Result<Vec<u64>, String> {
    match fs::read_dir(&d.disks) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.to_string()),
        Ok(all) => Ok(all.flatten().filter_map(|e| e.file_name().to_str()?.strip_prefix(SET_ASIDE)?.strip_prefix('-')?.parse().ok()).collect()),
    }
}

/// A computer's disks moved: done already is done
fn moved(from: &Path, to: &Path) -> Result<(), String> {
    if fs::symlink_metadata(from).is_err() && fs::symlink_metadata(to).is_ok() {
        return Ok(());
    }
    fs::rename(from, to).map_err(|e| e.to_string())
}

/// Something removed: gone already is removed
fn gone(removed: std::io::Result<()>) -> Result<(), String> {
    match removed {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_is_behind_only_when_the_box_has_a_newer_image() {
        let dir = scratch("behind");
        let images = dir.join("offered");
        fs::create_dir_all(&images).unwrap();
        fs::write(dir.join("v1.qcow2"), b"1").unwrap();
        std::os::unix::fs::symlink(dir.join("v1.qcow2"), images.join("nixos.qcow2")).unwrap();
        let tag = image_tag(&images, Os::Nixos).unwrap();
        let mut r: Record = serde_json::from_value(json!({
            "settings": serde_json::to_value(crate::computer::tests::sample()).unwrap(), "user": "u", "ssh_keys": [], "uid": 5000,
            "generation": 1, "backing": format!("/x/nixos-{tag}.qcow2"), "running": true, "saves": 0, "trashed": null
        })).unwrap();
        r.settings.os = Os::Nixos;
        assert!(!behind(&images, &r));
        fs::write(dir.join("v2.qcow2"), b"2").unwrap();
        fs::remove_file(images.join("nixos.qcow2")).unwrap();
        std::os::unix::fs::symlink(dir.join("v2.qcow2"), images.join("nixos.qcow2")).unwrap();
        assert!(behind(&images, &r));
        assert!(!behind(&dir.join("none"), &r), "no image now is nothing newer");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn users_are_never_shared() {
        assert_eq!(free_uid((100, 103), [100, 102].into_iter()), Some(101));
        assert_eq!(free_uid((100, 101), [100, 101].into_iter()), None);
        assert_eq!(free_uid((100, 101), std::iter::empty()), Some(100));
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("compute-host-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_planted_link_is_refused() {
        let d = scratch("link");
        let target = d.join("target");
        fs::write(&target, b"untouched").unwrap();
        let me = fs::metadata(&d).unwrap().uid();
        // a key or seed path where a link already waits
        std::os::unix::fs::symlink(&target, d.join("disk.key")).unwrap();
        assert!(create_file(&d.join("disk.key"), b"secret", me, 0o400).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"untouched");
        // a run directory that is a link
        std::os::unix::fs::symlink(&d, d.join("run")).unwrap();
        assert!(root_dir(&d.join("run"), 0o711).is_err());
        assert!(root_dir(&d.join("real"), 0o711).is_ok());
        // a disk that is a link
        std::os::unix::fs::symlink(&target, d.join("root.qcow2")).unwrap();
        assert!(regular(&d.join("root.qcow2")).is_err());
        assert!(regular(&target).is_ok());
        fs::remove_dir_all(&d).unwrap();
    }

    // a start after the box came back says why it started: booted into
    // another system, or the same one again; the service's own restart is
    // a plain start
    #[test]
    fn a_start_after_the_box_came_back() {
        let d = scratch("back");
        let cfg: Config = serde_json::from_value(json!({
            "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [100, 101],
            "state": d.join("state"), "run": d.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": "/i", "nested": false,
            "attach": "/a", "systemd_run": "/s", "systemctl": "/c", "mkfs_fat": "/m", "mcopy": "/mc", "cpu_millis": 1000, "memory": 1u64 << 30,
        })).unwrap();
        let mut h = Host::open(cfg.clone()).unwrap();
        assert_eq!(h.came_back("boot1", "/nix/store/a-system"), "started", "nothing known yet");
        assert_eq!(h.came_back("boot1", "/nix/store/a-system"), "started", "the service restarted, not the box");
        assert_eq!(h.came_back("boot2", "/nix/store/a-system"), "box-restarted");
        let mut h = Host::open(cfg).unwrap();
        assert_eq!(h.came_back("boot3", "/nix/store/b-system"), "box-updated", "kept on disk");
        fs::remove_dir_all(&d).unwrap();
    }

    // a game server's stop answered before it is done: it is written down as
    // ordered, another computer's orders go on, its own waits its turn, and
    // one the service ended before stopping is found again
    #[test]
    fn a_stop_that_waits_holds_up_only_its_own_server() {
        let d = scratch("waiting");
        let cfg: Config = serde_json::from_value(json!({
            "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [100, 101],
            "state": d.join("state"), "run": d.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": "/i", "nested": false,
            "attach": "/a", "systemd_run": "/s", "systemctl": "false", "mkfs_fat": "/m", "mcopy": "/mc", "cpu_millis": 8000, "memory": 32u64 << 30,
        })).unwrap();
        let mut h = Host::open(cfg.clone()).unwrap();
        let ids = ["0123456789abcdef", "1123456789abcdef"];
        for (n, id) in ids.iter().enumerate() {
            let mut r: Record = serde_json::from_value(json!({
                "settings": serde_json::to_value(crate::computer::tests::sample()).unwrap(), "user": "u", "ssh_keys": [], "uid": 100 + n,
                "generation": 1, "backing": "/x/games-1.qcow2", "running": true, "saves": 0, "trashed": null
            })).unwrap();
            r.settings.id = (*id).into();
            r.settings.os = Os::Games;
            h.state.computers.insert((*id).into(), r);
        }
        let stop = |id: &str| Order::Stop { id: id.into() };
        let job = h.begin(stop(ids[0])).unwrap();
        assert!(job.stopping_game().is_some());
        h.stop_ordered(ids[0]).unwrap();
        assert!(h.begin(stop(ids[1])).unwrap().stopping_game().is_some(), "another server's order goes on");
        assert!(h.begin(stop(ids[0])).is_err(), "its own waits its turn");
        assert_eq!(h.left_on(|_| true), [ids[0]]);
        let h = Host::open(cfg).unwrap();
        assert!(!h.state.computers[ids[0]].running, "kept on disk before the order is answered");
        assert_eq!(h.left_on(|id| id == ids[0]), [ids[0]]);
        assert!(h.left_on(|_| false).is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    // a game's stop outlasts the box's own starts, and ends with the owner's
    #[test]
    fn a_held_game_is_let_go_by_the_owners_orders_alone() {
        use crate::order::tests::{pins, signed};
        let d = scratch("held");
        let mut cfg: Config = serde_json::from_value(json!({
            "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [100, 101],
            "state": d.join("state"), "run": d.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": "/i", "nested": false,
            "attach": "/a", "systemd_run": "/s", "systemctl": "/c", "mkfs_fat": "/m", "mcopy": "/mc", "cpu_millis": 64000, "memory": 1u64 << 40,
        })).unwrap();
        let key = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        cfg.pins = pins(&key);
        let id = "0123456789abcdef";
        let mut r: Record = serde_json::from_value(json!({
            "settings": serde_json::to_value(crate::computer::tests::sample()).unwrap(), "user": "u", "ssh_keys": [], "uid": 100,
            "generation": 1, "backing": "/x/games-1.qcow2", "running": true, "saves": 0, "trashed": null
        })).unwrap();
        r.settings.id = id.into();
        assert!(!r.held, "a record kept before holds were has none");
        let mut h = Host::open(cfg.clone()).unwrap();
        h.state.computers.insert(id.into(), r);
        let held = |h: &Host| h.state.computers[id].held;
        h.hold(id, true).unwrap();
        assert!(held(&Host::open(cfg.clone()).unwrap()), "kept on disk");
        // the box's own start, at its boot or for a wake
        h.begin(Order::Start { id: id.into() }).unwrap();
        h.busy.clear();
        assert!(held(&h));
        for (n, order) in [Order::Start { id: id.into() }, Order::Stop { id: id.into() }].into_iter().enumerate() {
            h.hold(id, true).unwrap();
            h.take(&signed(&key, &cfg.pins, n as u64 + 1, &order, now())).unwrap();
            h.busy.clear();
            assert!(!held(&h), "{order:?}");
        }
        let _ = fs::remove_dir_all(&d);
    }

    // a closed account's computer (accounts.md, Closing an account): the
    // closing delete takes its start by signed time first; the closed purge
    // frees it only once signed time is 90 days past that, never by the
    // box's clock, and with no signed time nothing moves
    #[test]
    fn a_closed_accounts_purge_waits_for_ninety_days_of_signed_time() {
        use commonty_accounts_worker::closing::CLOSE_SECONDS;
        use commonty_storage::time_evidence::fake;
        use std::sync::atomic::{AtomicU64, Ordering};
        let d = scratch("closed");
        let mut cfg: Config = serde_json::from_value(json!({
            "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [100, 101],
            "state": d.join("state"), "run": d.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": "/i", "nested": false,
            "attach": "/a", "systemd_run": "/s", "systemctl": "false", "mkfs_fat": "/m", "mcopy": "/mc", "cpu_millis": 1000, "memory": 1u64 << 30,
        })).unwrap();
        cfg.time_policy = Some(fake::policy(90));
        let signed = Arc::new(AtomicU64::new(0));
        let t = signed.clone();
        let time: TimeFn = Arc::new(move |_: &Policy, n: &[u8; 32]| match t.load(Ordering::SeqCst) {
            0 => Err(std::io::Error::other("no operator answers")),
            at => Ok(fake::evidence(90, n, at)),
        });
        let id = "0123456789abcdef";
        let mut r: Record = serde_json::from_value(json!({
            "settings": serde_json::to_value(crate::computer::tests::sample()).unwrap(), "user": "u", "ssh_keys": [], "uid": 100,
            "generation": 1, "backing": "/x/nixos-1.qcow2", "running": false, "saves": 0, "trashed": 5
        })).unwrap();
        r.settings.id = id.into();
        fs::create_dir_all(d.join("state/trash").join(id)).unwrap();
        let job = |order: Order, r: &Record| Job { config: cfg.clone(), order, record: Some(r.clone()), uid: None, sleep: false, time: time.clone(), take: None };
        // no signed time: the close is not noted, and the controller asks again
        assert!(job(Order::Delete { id: id.into(), closing: true }, &r).run(&|_| Ok(())).is_err());
        signed.store(1_000_000, Ordering::SeqCst);
        let (Change::Set(noted), _) = job(Order::Delete { id: id.into(), closing: true }, &r).run(&|_| Ok(())).unwrap() else { panic!("set") };
        assert_eq!(noted.closing_start, Some(1_000_001));
        r = noted;
        // a closed purge before the 90 days, or with none noted: refused
        signed.store(1_000_001 + CLOSE_SECONDS - 1, Ordering::SeqCst);
        assert!(job(Order::Purge { id: id.into(), closed: true }, &r).run(&|_| Ok(())).is_err());
        let unnoted = Record { closing_start: None, ..r.clone() };
        signed.store(u64::MAX / 2, Ordering::SeqCst);
        assert!(job(Order::Purge { id: id.into(), closed: true }, &unnoted).run(&|_| Ok(())).is_err());
        assert!(d.join("state/trash").join(id).exists());
        // past them: freed
        signed.store(1_000_002 + CLOSE_SECONDS, Ordering::SeqCst);
        job(Order::Purge { id: id.into(), closed: true }, &r).run(&|_| Ok(())).unwrap();
        assert!(!d.join("state/trash").join(id).exists());
        fs::remove_dir_all(&d).unwrap();
    }

    // a game server between two boxes: whatever is cut short, it is off and
    // whole at home, one on its way out is never started, and one that came in
    // is the server only with its whole world
    #[test]
    fn a_server_leaves_one_box_and_arrives_on_another() {
        let d = scratch("moving");
        // a VM that is up while its file is there
        let ctl = d.join("systemctl");
        fs::write(&ctl, format!("#!/bin/sh\n[ -e {} ]\n", d.join("up").display())).unwrap();
        fs::set_permissions(&ctl, fs::Permissions::from_mode(0o755)).unwrap();
        let cfg: Config = serde_json::from_value(json!({
            "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [100, 101],
            "state": d.join("state"), "run": d.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": "/i", "nested": false,
            "attach": "/a", "systemd_run": "/s", "systemctl": ctl, "mkfs_fat": "/m", "mcopy": "/mc", "cpu_millis": 1000, "memory": 1u64 << 30,
        })).unwrap();
        let id = "0123456789abcdef";
        let mut r: Record = serde_json::from_value(json!({
            "settings": serde_json::to_value(crate::computer::tests::sample()).unwrap(), "user": "u", "ssh_keys": [], "uid": 100,
            "generation": 1, "backing": "/x/games-1.qcow2", "running": true, "saves": 0, "trashed": null
        })).unwrap();
        r.settings.id = id.into();
        r.settings.os = Os::Games;
        let disks = d.join("state/computers").join(id);
        fs::create_dir_all(&disks).unwrap();
        let up = d.join("up");
        let host = std::sync::Mutex::new(Host::open(cfg.clone()).unwrap());
        host.lock().unwrap().state.computers.insert(id.into(), r.clone());
        let now = |h: &std::sync::Mutex<Host>| lock(h).state.computers[id].clone();
        let order = |take: Option<TakeFn>, o: Order| {
            lock(&host).take_world = take;
            work_as(&host, None, |h| h.begin(o))
        };
        let (dd, gone) = (disks.clone(), up.clone());
        let whole: TakeFn = Arc::new(move |_, _, _| {
            fs::write(dd.join(crate::games::ASLEEP_COPY), "world").unwrap();
            fs::write(dd.join(crate::games::ASLEEP_META), r#"{"save":1,"final":true}"#).unwrap();
            fs::remove_file(&gone).map_err(|e| e.to_string())
        });
        let gone = up.clone();
        let cut: TakeFn = Arc::new(move |_, _, _| {
            fs::remove_file(&gone).unwrap();
            Err("too large".into())
        });
        let leave = || Order::Leave { id: id.into() };
        // its world does not come out: off, whole, and free to start
        fs::write(&up, "").unwrap();
        assert_eq!(order(Some(cut), leave()).unwrap_err(), "too large");
        assert_eq!((now(&host).running, now(&host).moving), (false, None));
        // off with its world inside, and no room to have it taken out
        assert_eq!(order(None, leave()).unwrap_err(), "this box has no room for it now");
        // a stop takes the world out, so one that is off leaves without room
        fs::write(&up, "").unwrap();
        order(Some(whole.clone()), Order::Stop { id: id.into() }).unwrap();
        assert!(crate::games::world_out(&disks).unwrap());
        // unless that one left the mods out: it is taken again, and a move that
        // can't have them leaves the server here
        let meta = disks.join(crate::games::ASLEEP_META);
        let whole_meta = fs::read(&meta).unwrap();
        fs::write(&meta, r#"{"save":1,"final":true,"without_mods":true}"#).unwrap();
        assert_eq!(order(None, leave()).unwrap_err(), "this box has no room for it now");
        assert_eq!(now(&host).moving, None);
        fs::write(&meta, whole_meta).unwrap();
        order(None, leave()).unwrap();
        assert_eq!(now(&host).moving, Some(Moving::Leaving));
        // never started, resized or made anew, also by a box back from a boot
        for o in [Order::Start { id: id.into() }, Order::Rebuild { id: id.into(), os: None, wipe: false }, Order::Resize { settings: r.settings.clone() }, Order::Discard { id: id.into() }] {
            assert!(order(None, o.clone()).is_err(), "{o:?}");
        }
        let back = Host::open(cfg.clone()).unwrap();
        assert!(back.wanted().is_empty() && back.state.computers[id].moving == Some(Moving::Leaving));
        order(None, leave()).unwrap();
        // it stays: free to start, though this box has no room now
        order(None, Order::Stay { id: id.into() }).unwrap();
        assert_eq!(now(&host).moving, None);
        assert_eq!(order(None, Order::Start { id: id.into() }).unwrap_err(), "this box has no room for it now");
        // gone to the other box: in Trash, and not startable from there either
        order(None, leave()).unwrap();
        order(None, Order::Delete { id: id.into(), closing: false }).unwrap();
        assert!(order(None, Order::Start { id: id.into() }).is_err() && d.join("state/trash").join(id).join(crate::games::ASLEEP_COPY).exists());

        // the other box: made to arrive under a name of its own
        fs::create_dir_all(&disks).unwrap();
        let nic = |node: &str| vec![crate::computer::Nic { network: "ab".repeat(32), node: node.into() }];
        let server = Computer { networks: nic("craft.dana"), ..r.settings.clone() };
        let mut there = Record { running: true, moving: Some(Moving::Arriving), ..r.clone() };
        there.settings.networks = nic("arriving.craft.dana");
        lock(&host).state.computers.insert(id.into(), there.clone());
        let arrive = |s: &Computer| Order::Arrive { settings: s.clone() };
        assert_eq!(order(None, arrive(&server)).unwrap_err(), "its world has not come whole");
        fs::write(disks.join(crate::games::ARRIVED), "{}").unwrap();
        assert!(order(None, arrive(&Computer { memory: 5 << 30, ..server.clone() })).is_err(), "nothing else changes with it");
        order(None, arrive(&server)).unwrap();
        assert_eq!((now(&host).running, now(&host).moving, now(&host).settings), (false, Some(Moving::Arrived), server.clone()));
        order(None, arrive(&server)).unwrap();
        // one that never became the server goes; one that did never does
        order(None, Order::Discard { id: id.into() }).unwrap();
        assert!(!disks.exists() && lock(&host).state.computers.is_empty());
        lock(&host).state.computers.insert(id.into(), Record { moving: None, ..there });
        assert!(order(None, Order::Discard { id: id.into() }).unwrap_err().contains("did not arrive"));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn disks_name_only_what_the_box_gave_them() {
        let ok = r#"{"format":"qcow2","full-backing-filename":"/var/lib/commonty-compute/images/nixos-1.qcow2","format-specific":{"data":{}}}"#;
        assert!(disk_ok(ok, Some(Path::new("/var/lib/commonty-compute/images/nixos-1.qcow2"))).is_ok());
        assert!(disk_ok(ok, None).is_err(), "home has no backing file");
        assert!(disk_ok(ok, Some(Path::new("/etc/shadow"))).is_err());
        let data = r#"{"format":"qcow2","format-specific":{"data":{"data-file":"/etc/shadow"}}}"#;
        assert!(disk_ok(data, None).is_err());
        assert!(disk_ok(r#"{"format":"raw"}"#, None).is_err());
        assert!(disk_ok(r#"{"format":"qcow2","format-specific":{"data":{}}}"#, None).is_ok());
    }
}
