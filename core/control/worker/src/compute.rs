//! Remote computers as the controller places them (docs/design/compute.md,
//! Remote computers and Where things run). A member's device asks for a
//! computer; the controller picks a box it may run on, places it on the
//! member's private network (network.rs) and keeps the orders for that box,
//! each with the next count of the box's sequence. A box's agent asks for
//! the orders past the last it handed on (`compute-orders`, on the hint
//! `compute-v1` and hourly), and they are signed afresh for that ask, for
//! this box and the controller's epoch, to last two minutes: the box's
//! compute service (commonty-compute-box, order.rs) takes each once, in
//! order. Nothing is written per ask.
//!
//! Which boxes host computers is the release's word: capabilities `compute`,
//! `compute-cpu:<thousandths>` and `compute-memory:<MiB>` (the box's facts
//! through os/services/compute/capability.nix). Which OS images a box has
//! built is what it sees on itself (protocol::Observed), and KVM too.
use crate::wire::Envelope;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// what a box's compute service takes (commonty-compute-box, order.rs)
pub const OPERATION: &str = "compute-v1";
/// how long a signed order lasts: within what a box takes (wire.rs)
pub const SIGNED_FOR: u64 = 120;
/// an order waits for its box this long at most
pub const WAIT: u64 = 86_400;
/// orders waiting for one box, at most
pub const MOST_WAITING: usize = 32;
/// orders in one answer, at most: the agent asks again past the last
pub const MOST_ANSWER: usize = 4;
/// computers one member keeps, at most
pub const MOST_PER_MEMBER: usize = 16;
/// computers one controller keeps, at most
pub const MOST: usize = 10_000;
/// the QEMU process's own memory beside the guest's (commonty-compute-box
/// computer.rs OVERHEAD)
pub const OVERHEAD: u64 = 256 << 20;
const GIB: u64 = 1 << 30;
/// OS images a box may be asked for (commonty-compute-box `Os`): a
/// computer's, and `games`, the one image of every game server (games.md)
pub const OSES: &[&str] = &["ubuntu", "debian", "fedora", "nixos", GAMES_OS];
/// the game servers' image word
pub const GAMES_OS: &str = "games";

/// The fleet's numbers for computers (fleet.json `compute`, in the
/// deployment): the share of a box an owner may pin, and the always-on
/// allowance on other people's boxes.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    pub pin_percent: u64,
    pub always_on: Res,
    /// game servers one member runs at once on other people's boxes
    /// (games.md, Where they run)
    #[serde(default = "one")]
    pub games_elsewhere: u64,
}
fn one() -> u64 {
    1
}
impl Default for Policy {
    fn default() -> Self {
        Policy { pin_percent: 50, always_on: Res { cpu_millis: 2000, memory: 4 * GIB }, games_elsewhere: 1 }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Res {
    pub cpu_millis: u64,
    pub memory: u64,
}
impl Res {
    pub(crate) fn add(self, o: Res) -> Res {
        Res { cpu_millis: self.cpu_millis.saturating_add(o.cpu_millis), memory: self.memory.saturating_add(o.memory) }
    }
    pub(crate) fn within(self, limit: Res) -> bool {
        self.cpu_millis <= limit.cpu_millis && self.memory <= limit.memory
    }
    pub(crate) fn less(self, o: Res) -> Res {
        Res { cpu_millis: self.cpu_millis.saturating_sub(o.cpu_millis), memory: self.memory.saturating_sub(o.memory) }
    }
    pub(crate) fn core(self) -> commonty_compute_core::placement::Res {
        commonty_compute_core::placement::Res { cpu_millis: self.cpu_millis, memory: self.memory }
    }
    pub(crate) fn of(r: commonty_compute_core::placement::Res) -> Res {
        Res { cpu_millis: r.cpu_millis, memory: r.memory }
    }
}

/// What a member asks for (the app's "create computer")
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ask {
    /// 16 lowercase hex digits, made by the app
    pub id: String,
    /// its name on the member's private network: `<name>.<member>.internal`
    pub name: String,
    /// the OS image's word (OSES); taken from `image` when that is given
    #[serde(default)]
    pub os: String,
    /// the image library's id (docs/design/images.md, Computers), as the
    /// app's picker gives it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    pub cpu_millis: u64,
    pub memory: u64,
    pub root_bytes: u64,
    pub home_bytes: u64,
    /// `any` or `myHardwareOnly`
    #[serde(rename = "where")]
    pub place: String,
    /// the member's login on it
    pub user: String,
    pub ssh_keys: Vec<String>,
}

/// One computer, as the controller keeps it
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    /// the member's account
    pub owner: String,
    pub name: String,
    pub os: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    pub res: Res,
    pub mine_only: bool,
    /// on the member's own box (charged to no allowance)
    pub ours: bool,
    pub box_id: u64,
    pub box_key: String,
    /// the member's word: running or stopped
    pub running: bool,
    /// in the box's Trash since
    #[serde(default)]
    pub trashed: u64,
    /// its box refused to make it (a definite answer, never an unknown
    /// one): there is nothing on the box to start. Cleared when a later
    /// order of it succeeds
    #[serde(default, skip_serializing_if = "is_false")]
    pub unmade: bool,
    /// a purge waits for its box
    #[serde(default, skip_serializing_if = "is_false")]
    pub purging: bool,
    /// its owner closed their account: put in Trash with the box noting
    /// when by signed time (accounts.md, Closing an account), and whether
    /// that close is what put it there (a restore takes it back out)
    #[serde(default, skip_serializing_if = "is_false")]
    pub closing: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub trashed_by_close: bool,
    /// its box said it took the closing delete (noted its start)
    #[serde(default, skip_serializing_if = "is_false")]
    pub closing_confirmed: bool,
    /// what its box said when the last order failed, until one succeeds
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub failed: String,
    /// its disks as made (0 for one kept before they were)
    #[serde(default)]
    pub root_bytes: u64,
    #[serde(default)]
    pub home_bytes: u64,
    /// what it is: a member's computer, or a game server (games.md), which
    /// the Games service shows and the Computers page never does
    #[serde(default = "computer_kind")]
    pub kind: String,
    /// a game server's catalogue id
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub game: String,
    /// a game server's chip-ins, by giver (account hex): part of their
    /// allowance on other people's boxes, given to it (games.md, Chip in)
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub chips: BTreeMap<String, Res>,
    /// the newest version of its owner's signed invite list seen with a
    /// chip-in: an older one is refused
    #[serde(default, skip_serializing_if = "is_zero")]
    pub invites_seen: u64,
    /// a game server's sizes before a resize its box has not answered yet:
    /// it is charged the larger of each until then, and put back if the
    /// box refuses
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resizing: Option<Before>,
    /// its box refused the last resize (kept until one succeeds, whatever
    /// else succeeds meanwhile)
    #[serde(default, skip_serializing_if = "is_false")]
    pub resize_failed: bool,
    /// a new name its box has not answered yet: the name before it, which
    /// stays the computer's on the network too until then, and is its name
    /// again if the box refuses
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renaming: Option<String>,
    /// why its box refused the last new name, until the next one is asked
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rename_failed: String,
    /// a new name whose outcome the box could not say: when it is asked
    /// again, and the order
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rename_again: Option<(u64, String)>,
}

/// What a resize replaced
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Before {
    pub res: Res,
    pub root_bytes: u64,
    pub home_bytes: u64,
}

impl Kept {
    /// What it may take on its box: its size, and while a resize waits the
    /// larger of that and the size before
    pub fn held(&self) -> Res {
        match self.resizing {
            Some(b) => Res { cpu_millis: self.res.cpu_millis.max(b.res.cpu_millis), memory: self.res.memory.max(b.res.memory) },
            None => self.res,
        }
    }
}

pub const KIND_COMPUTER: &str = "computer";
pub const KIND_GAME: &str = "game-server";
fn is_zero(n: &u64) -> bool {
    *n == 0
}
fn computer_kind() -> String {
    KIND_COMPUTER.into()
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// What a box's agent says of an order it handed on (`compute-orders`'
/// `done`): its count, and the box's refusal or failure if any
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Done {
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// the box gave no definite answer and its status showed none either
    /// (the agent fails closed): the error says so, and nothing is taken as
    /// done or as refused
    #[serde(default, skip_serializing_if = "is_false")]
    pub unknown: bool,
}

/// outcomes in one ask, at most
pub const MOST_DONE: usize = 16;
/// a box's failure as kept, at most this many bytes
pub const FAILED_MAX: usize = 200;

// a box's words as kept: one line, at most FAILED_MAX bytes
fn refusal(e: &str) -> String {
    let mut e: String = e.chars().filter(|c| !c.is_control()).collect();
    if e.len() > FAILED_MAX {
        let mut at = FAILED_MAX;
        while !e.is_char_boundary(at) {
            at -= 1;
        }
        e.truncate(at);
    }
    if e.is_empty() { "its box gave no reason".into() } else { e }
}

/// One order waiting for its box: its count, and what it says
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Waiting {
    pub seq: u64,
    pub at: u64,
    pub order: String,
    /// a stop a revocation made, or a new name: it waits until its box takes
    /// it, however long that is, so what was revoked never runs again unseen
    /// and a computer is never left between two names
    #[serde(default, skip_serializing_if = "is_false")]
    pub durable: bool,
}
impl Waiting {
    /// whether it still waits for its box at `now`
    pub fn live(&self, now: u64) -> bool {
        self.durable || self.at.saturating_add(WAIT) > now
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BoxOrders {
    /// the last count given out for this box
    pub seq: u64,
    pub waiting: Vec<Waiting>,
}

/// A member's allowance in all, and the boxes whose size is in it
#[derive(Clone, Debug, Default)]
pub struct Counted {
    pub all: Res,
    pub boxes: BTreeSet<u64>,
    /// the cores and memory of all their boxes, in the signed inventory or
    /// not: half of it is what My hardware only may reserve
    pub own: Res,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Computers {
    /// by id
    pub kept: BTreeMap<String, Kept>,
    /// by box id
    pub boxes: BTreeMap<String, BoxOrders>,
    /// boxes with new orders since the last save: told `compute-v1`
    #[serde(skip)]
    pub changed: BTreeSet<String>,
    /// each member's allowance in all, by account hex, from the boxes that
    /// count (the engine sets it before it asks). Not set: the least
    #[serde(skip)]
    pub allowances: BTreeMap<String, Counted>,
    /// game servers whose box just refused a resize: their old size is
    /// admitted again (`settle_games`)
    #[serde(skip)]
    pub refused_resizes: BTreeSet<String>,
    /// new names a box just answered for (`settle_names`)
    #[serde(skip)]
    renamed: Vec<Renamed>,
    /// accounts closed by their owners, by account hex: the close's place
    /// in the users log and when this controller first saw it
    #[serde(default)]
    pub closed_seen: BTreeMap<String, (u64, u64)>,
}

/// A new name its box answered: of the two, `gone` is the computer's no more
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renamed {
    pub owner: String,
    pub name: String,
    pub gone: String,
    pub box_key: String,
    /// in Trash meanwhile: on no network by either name
    pub trashed: bool,
}

/// Whether a box's release says it takes a computer's new name
pub fn takes_names<'a>(capabilities: impl IntoIterator<Item = &'a String>) -> bool {
    capabilities.into_iter().any(|c| c == "compute-rename")
}

/// how long an order whose outcome the box could not say waits before it is
/// asked again
const ASK_AGAIN: u64 = 300;

/// A box as placement sees it
#[derive(Clone, Debug)]
pub struct Candidate {
    pub id: u64,
    pub key: String,
    pub name: String,
    pub active: bool,
    /// the member's own (its owner tag is theirs)
    pub ours: bool,
    /// the fleet's own boxes, in the admin's signed inventory: the only
    /// other people's boxes that count as genuine until boxes attest
    pub genuine: bool,
    pub capabilities: Vec<String>,
    pub kvm: bool,
    pub images: Vec<String>,
    /// what CI jobs placed there take, of the same room
    pub jobs: Res,
}
/// Whether a box's release says its room is CI jobs' too. One that does not
/// is placed on as before: its jobs are not counted against it, nor its
/// computers against its jobs
pub fn shares_room<'a>(capabilities: impl IntoIterator<Item = &'a String>) -> bool {
    capabilities.into_iter().any(|c| c == "compute-shared")
}

/// The room a box's release gives computers, and CI jobs beside them, if it
/// hosts computers
pub fn room_of<'a>(capabilities: impl IntoIterator<Item = &'a String> + Clone) -> Option<Res> {
    if !capabilities.clone().into_iter().any(|c| c == "compute") {
        return None;
    }
    let num = |p: &str| capabilities.clone().into_iter().find_map(|c| c.strip_prefix(p).and_then(|n| n.parse::<u64>().ok()));
    Some(Res { cpu_millis: num("compute-cpu:")?, memory: num("compute-memory:")?.checked_mul(1 << 20)? })
}
/// The size of a box as its signed release says it: the whole machine, or
/// for a release that does not, what it gives computers
pub fn size_of(capabilities: &[String]) -> Option<Res> {
    let num = |p: &str| capabilities.iter().find_map(|c| c.strip_prefix(p).and_then(|n| n.parse::<u64>().ok()));
    let res = |cpu: &str, memory: &str| Some(Res { cpu_millis: num(cpu)?, memory: num(memory)?.checked_mul(1 << 20)? });
    res("box-cpu:", "box-memory:").or_else(|| room_of(capabilities))
}

impl Candidate {
    /// What its release gives computers, if it hosts them
    pub fn capacity(&self) -> Option<Res> {
        room_of(&self.capabilities)
    }
}

pub(crate) fn hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A name on the private networks: one label (commonty-network's `label`)
pub(crate) fn label_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 40
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// commonty-network's `addr::label`: a member's name as a label
pub fn label(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out.truncate(63);
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// commonty-network's `NetId::of("member", account)`, as hex
pub fn member_network(account: &[u8; 32]) -> String {
    let mut h = Sha256::new();
    h.update(b"commonty network v1\0");
    h.update(b"member");
    h.update([0]);
    h.update(account);
    hex::encode(h.finalize())
}

/// What a member hears when a box's room is taken (compute.md, Where things
/// run): nothing running is ever stopped to make it
pub const NO_ROOM: &str = "no room right now";
/// and when My hardware only would reserve more than its share of a box
pub const MOST_RESERVED: &str = "My hardware only reserves at most half of what your boxes have, all together: choose less, or Any box";

/// and when a restore from Trash would
pub const RESTORE_PAST_HALF: &str = "My hardware only reserves at most half of what your boxes have, all together: delete another computer or game server of yours first, then restore this one";

/// Asked more than any box that may run it could ever take: what the largest
/// can, its room empty (the QEMU's own memory off it)
pub fn past_any_box(b: &Candidate, cap: Res) -> String {
    let tenths = cap.memory.saturating_sub(OVERHEAD) * 10 / GIB;
    format!("the most one computer can take on {} is {} cores and {}.{} GB: choose less", b.name, cap.cpu_millis as f64 / 1000.0, tenths / 10, tenths % 10)
}

/// The library's images boxes build for computers now, and the OS word a
/// box's order names (images.md, Migration: the fleet's NixOS is
/// commonty/nixos); a member's own images follow once boxes build them
pub const IMAGES: &[(&str, &str)] = &[("commonty/nixos", "nixos")];

pub fn image_os(id: &str) -> Option<&'static str> {
    IMAGES.iter().find(|(i, _)| *i == id).map(|(_, o)| *o)
}

/// The library id a kept computer shows: its own, or the fleet's image of
/// its OS for one made before the library
pub fn image_of(k: &Kept) -> String {
    k.image.clone().unwrap_or_else(|| IMAGES.iter().find(|(_, o)| *o == k.os).map_or_else(|| format!("commonty/{}", k.os), |(i, _)| i.to_string()))
}

impl Ask {
    /// The OS word the box's order names
    pub fn os_word(&self) -> &str {
        self.image.as_deref().and_then(image_os).unwrap_or(&self.os)
    }

    /// The rules the box checks again (commonty-compute-box, computer.rs and
    /// order.rs), so a member hears at once what it would refuse
    pub fn check(&self) -> Result<(), String> {
        if !hex(&self.id, 16) {
            return Err("a computer's id is 16 lowercase hex digits".into());
        }
        if !label_ok(&self.name) {
            return Err("a name of lowercase letters, digits and -, at most 40".into());
        }
        if let Some(id) = &self.image {
            match image_os(id) {
                Some(os) if self.os.is_empty() || self.os == os => {}
                Some(_) => return Err("the image and the OS disagree".into()),
                None => return Err(format!("{id}: not an image boxes build for computers yet")),
            }
        } else if !OSES.contains(&self.os.as_str()) || self.os == GAMES_OS {
            return Err("an OS image: ubuntu, debian, fedora or nixos".into());
        }
        if self.cpu_millis < 250 || !self.cpu_millis.is_multiple_of(250) || self.cpu_millis > 64_000 {
            return Err("cores in quarters, from a quarter to 64".into());
        }
        if self.memory < GIB / 2 || !self.memory.is_multiple_of(1 << 20) || self.memory > 512 * GIB {
            return Err("memory in whole MiB, from 512 MiB".into());
        }
        if self.root_bytes < 8 * GIB || !self.root_bytes.is_multiple_of(GIB) || self.root_bytes > 16384 * GIB {
            return Err("a system disk in whole GiB, from 8 GiB".into());
        }
        if self.home_bytes < GIB || !self.home_bytes.is_multiple_of(GIB) || self.home_bytes > 16384 * GIB {
            return Err("a home disk in whole GiB, from 1 GiB".into());
        }
        if !matches!(self.place.as_str(), "any" | "myHardwareOnly") {
            return Err("where: any or myHardwareOnly".into());
        }
        let user_ok = !self.user.is_empty()
            && self.user.len() <= 32
            && self.user.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
            && self.user.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
        if !user_ok {
            return Err("a user name: lowercase letters, digits, - and _, starting with a letter, at most 32".into());
        }
        if self.ssh_keys.is_empty() || self.ssh_keys.len() > 16 || self.ssh_keys.iter().any(|k| k.len() > 1024 || k.chars().any(char::is_control)) {
            return Err("one to 16 SSH keys, one line each".into());
        }
        Ok(())
    }

    fn res(&self) -> Res {
        Res { cpu_millis: self.cpu_millis, memory: self.memory }
    }
}

impl BoxOrders {
    /// Whether an order of computer `id` with one of these verbs waits
    fn waits(&self, id: &str, verbs: &[&str]) -> bool {
        self.waiting.iter().any(|w| {
            serde_json::from_str::<serde_json::Value>(&w.order).is_ok_and(|v| {
                let of = v.get("id").or_else(|| v.get("settings").and_then(|s| s.get("id")));
                of.is_some_and(|of| of == id) && v["do"].as_str().is_some_and(|d| verbs.contains(&d))
            })
        })
    }
}

impl Computers {
    /// The member's computers
    pub fn of<'a>(&'a self, owner: &'a str) -> impl Iterator<Item = (&'a String, &'a Kept)> {
        self.kept.iter().filter(move |(_, k)| k.owner == owner)
    }

    /// Whether a stopped computer (or game server) has room to run again on
    /// its box, beside what runs there now. One that runs already, or a box
    /// that names no room, is left to the box
    fn may_start(&self, id: &str, boxes: &[Candidate]) -> Result<(), String> {
        let Some(k) = self.kept.get(id).filter(|k| !k.running && k.trashed == 0) else { return Ok(()) };
        let Some((cap, jobs)) = boxes.iter().find(|b| b.id == k.box_id && shares_room(&b.capabilities)).and_then(|b| Some((b.capacity()?, b.jobs))) else { return Ok(()) };
        let need = Res { cpu_millis: k.held().cpu_millis, memory: k.held().memory + OVERHEAD };
        if !self.running_on(k.box_id).add(jobs).add(need).within(cap) {
            // a game's page says the numbers (games.md, The Games screen)
            if k.kind == KIND_GAME {
                self.room_there(id, k, boxes)?;
            }
            return Err(NO_ROOM.into());
        }
        Ok(())
    }

    /// What is checked before a member's `change` of one of their things
    pub fn may_change(&self, owner: &str, id: &str, what: &str, boxes: &[Candidate], policy: &Policy) -> Result<(), String> {
        if matches!(what, "start" | "restart") {
            self.may_start(id, boxes)?;
        }
        // a thing in Trash reserves nothing: back out of it, it reserves again
        let back = self.kept.get(id).filter(|k| what == "restore" && k.owner == owner && k.trashed != 0 && k.mine_only && k.ours);
        if back.is_some_and(|k| !k.held().within(self.reservable(owner, Some(id), policy))) {
            return Err(RESTORE_PAST_HALF.into());
        }
        Ok(())
    }

    /// What the member may still reserve with My hardware only, all but
    /// `except`: `pin_percent` of the cores and memory of all their boxes
    /// together, less all they reserve, on whichever box. What one box takes
    /// is bounded by its room alone, and Any box never counts
    pub(crate) fn reservable(&self, owner: &str, except: Option<&str>, policy: &Policy) -> Res {
        use commonty_compute_core::placement::pin_limit;
        let own = self.allowances.get(owner).map_or(Res::default(), |c| c.own);
        let reserved = self
            .of(owner)
            .filter(|(id, k)| k.mine_only && k.trashed == 0 && Some(id.as_str()) != except)
            .fold(Res::default(), |r, (_, k)| r.add(k.held()));
        Res::of(pin_limit(own.core(), policy.pin_percent)).less(reserved)
    }

    /// What runs on each box that has a computer running
    pub(crate) fn held_by_box(&self) -> std::collections::BTreeMap<u64, Res> {
        self.kept.values().filter(|k| k.running && k.trashed == 0).map(|k| (k.box_id, self.running_on(k.box_id))).collect()
    }

    /// What runs on a box now (the member's word), the QEMU's own included
    pub(crate) fn running_on(&self, box_id: u64) -> Res {
        self.kept
            .values()
            .filter(|k| k.box_id == box_id && k.running && k.trashed == 0)
            .fold(Res::default(), |r, k| r.add(Res { cpu_millis: k.held().cpu_millis, memory: k.held().memory + OVERHEAD }))
    }

    /// Where a member's new computer goes: a box that hosts computers, has
    /// KVM and the image, may run it by the member's choice, and has room
    /// for it (My hardware only within half of what the member's boxes have; other
    /// people's boxes within the always-on allowance). The member's own box
    /// first, then the one with the most memory free.
    pub fn choose<'a>(&self, owner: &str, ask: &Ask, boxes: &'a [Candidate], policy: &Policy) -> Result<&'a Candidate, String> {
        let mine_only = ask.place == "myHardwareOnly";
        let need = Res { cpu_millis: ask.cpu_millis, memory: ask.memory + OVERHEAD };
        let free = self.free_elsewhere(owner, policy, None);
        let mut best: Option<(&Candidate, bool, u64)> = None;
        let mut why = "no box hosts computers yet";
        // the largest box that may run it, and whether any could ever take it
        let mut largest: Option<(&Candidate, Res)> = None;
        let mut fits_one = false;
        // more than they may still reserve, whichever box
        let mut past_share = false;
        for b in boxes {
            let Some(cap) = b.capacity() else { continue };
            if !b.active {
                continue;
            }
            // placement's rule (commonty-compute-core `may_run`): own boxes
            // always, others' only for "any box", genuine and willing
            if !(b.ours || (!mine_only && b.genuine)) {
                why = if mine_only { "none of your boxes hosts computers" } else { why };
                continue;
            }
            if !b.kvm || !b.images.iter().any(|i| i == ask.os_word()) {
                why = "no box that may run it has that OS image ready";
                continue;
            }
            if largest.is_none_or(|(_, l)| (cap.memory, cap.cpu_millis) > (l.memory, l.cpu_millis)) {
                largest = Some((b, cap));
            }
            fits_one |= need.within(cap);
            if mine_only && b.ours && !ask.res().within(self.reservable(owner, None, policy)) {
                past_share = true;
                continue;
            }
            let used = self.running_on(b.id).add(b.jobs);
            if !used.add(need).within(cap) {
                why = NO_ROOM;
                continue;
            }
            if !b.ours && !ask.res().within(free) {
                why = "past your allowance on other people's boxes";
                continue;
            }
            let room = cap.memory.saturating_sub(used.memory);
            if best.is_none_or(|(_, ours, f)| (b.ours, room) > (ours, f)) {
                best = Some((b, b.ours, room));
            }
        }
        best.map(|(b, _, _)| b).ok_or_else(|| match largest {
            _ if past_share => MOST_RESERVED.into(),
            Some((b, cap)) if !fits_one => past_any_box(b, cap),
            _ => why.to_string(),
        })
    }

    /// The largest computer the member could make now by their choice, on
    /// one box: the cores and memory free there under the same rules as
    /// `choose` (room on the box, the half rule for My
    /// hardware only, the always-on allowance on others'), and that box.
    /// None when no box may take even the smallest.
    pub fn room<'a>(&self, owner: &str, mine_only: bool, os: &str, boxes: &'a [Candidate], policy: &Policy) -> Option<(Res, &'a Candidate)> {
        let allowance = self.free_elsewhere(owner, policy, None);
        let min = |a: Res, b: Res| Res { cpu_millis: a.cpu_millis.min(b.cpu_millis), memory: a.memory.min(b.memory) };
        let mut best: Option<(Res, &Candidate)> = None;
        for b in boxes {
            let Some(cap) = b.capacity() else { continue };
            if !b.active || !(b.ours || (!mine_only && b.genuine)) || !b.kvm || !b.images.iter().any(|i| i == os) {
                continue;
            }
            let mut free = cap.less(self.running_on(b.id).add(b.jobs));
            free.memory = free.memory.saturating_sub(OVERHEAD);
            if mine_only && b.ours {
                free = min(free, self.reservable(owner, None, policy));
            }
            if !b.ours {
                free = min(free, allowance);
            }
            // what a computer may be: quarters of a core, whole MiB
            free = Res { cpu_millis: free.cpu_millis / 250 * 250, memory: free.memory >> 20 << 20 };
            if free.cpu_millis < 250 || free.memory < GIB / 2 {
                continue;
            }
            if best.is_none_or(|(r, _)| (free.memory, free.cpu_millis) > (r.memory, r.cpu_millis)) {
                best = Some((free, b));
            }
        }
        best
    }

    // whether the box takes one more order now
    fn may_push(&mut self, box_id: u64, now: u64) -> Result<(), String> {
        let orders = self.boxes.entry(box_id.to_string()).or_default();
        orders.waiting.retain(|w| w.live(now));
        if orders.waiting.len() >= MOST_WAITING {
            return Err("that box has as many orders waiting as it takes; try again later".into());
        }
        Ok(())
    }

    pub(crate) fn push(&mut self, box_id: u64, box_key: &str, order: serde_json::Value, now: u64) -> Result<(), String> {
        self.may_push(box_id, now)?;
        self.push_with(box_id, box_key, order, false, now);
        Ok(())
    }

    /// An order that goes whatever waits already: a stop a revocation or a
    /// chip-in taken back makes (one for each server that was running, so
    /// still bounded)
    pub(crate) fn push_anyway(&mut self, box_id: u64, box_key: &str, order: serde_json::Value, now: u64) {
        self.push_with(box_id, box_key, order, true, now);
    }

    fn push_with(&mut self, box_id: u64, box_key: &str, order: serde_json::Value, durable: bool, now: u64) {
        let orders = self.boxes.entry(box_id.to_string()).or_default();
        orders.waiting.retain(|w| w.live(now));
        // never below a thousand a second of the clock: a state that went
        // back (a lost update) never gives a count out twice
        orders.seq = orders.seq.saturating_add(1).max(now.saturating_mul(1000));
        orders.waiting.push(Waiting { seq: orders.seq, at: now, order: order.to_string(), durable });
        self.changed.insert(box_key.to_string());
    }

    /// Whether the member has a computer or a game server by this name, or
    /// one that may yet have it again
    pub(crate) fn named(&self, owner: &str, name: &str) -> bool {
        self.of(owner).any(|(_, k)| k.name == name || k.renaming.as_deref() == Some(name))
    }

    /// Another name for one of the member's computers: its host name inside
    /// and its name on their network, `member` theirs there. Its box puts it
    /// on, restarting one that runs; until the box answers it has both names
    /// on the network, so whichever it is up by is reached
    pub fn rename(&mut self, owner: &[u8; 32], member: &str, id: &str, name: &str, now: u64) -> Result<Kept, String> {
        let owner_hex = hex::encode(owner);
        let k = self.kept.get(id).filter(|k| k.owner == owner_hex && k.kind == KIND_COMPUTER).cloned().ok_or("no computer of yours by that id")?;
        if k.purging {
            return Err("that computer is being purged".into());
        }
        if k.trashed != 0 {
            return Err("that computer is in Trash".into());
        }
        if k.unmade {
            return Err("its box could not make it: delete it and make another".into());
        }
        if !label_ok(name) {
            return Err("a name of lowercase letters, digits and -, at most 40".into());
        }
        if k.renaming.is_some() {
            return Err("its box is still putting the last name on it".into());
        }
        if k.name == name {
            return Ok(k);
        }
        if self.named(&owner_hex, name) {
            return Err("you have a computer by that name already".into());
        }
        let me = label(member);
        if me.is_empty() {
            return Err("your name makes no network name".into());
        }
        let order = serde_json::json!({ "do": "rename", "id": id, "name": name,
            "networks": [{ "network": member_network(owner), "node": format!("{name}.{me}") }] });
        // never lost on the way: both names are held until it is answered
        self.may_push(k.box_id, now)?;
        self.push_with(k.box_id, &k.box_key, order, true, now);
        let k = Kept { name: name.into(), renaming: Some(k.name), rename_failed: String::new(), ..k };
        self.kept.insert(id.to_string(), k.clone());
        Ok(k)
    }

    /// A member's new computer on `on`, on the member's own network as
    /// `<name>.<member>`, created and started there
    pub fn create(&mut self, owner: &[u8; 32], member: &str, ask: &Ask, on: &Candidate, now: u64) -> Result<(), String> {
        ask.check()?;
        let owner_hex = hex::encode(owner);
        if self.kept.contains_key(&ask.id) {
            return Err("a computer with that id is kept already".into());
        }
        if self.named(&owner_hex, &ask.name) {
            return Err("you have a computer by that name already".into());
        }
        if self.of(&owner_hex).count() >= MOST_PER_MEMBER || self.kept.len() >= MOST {
            return Err("as many computers as are kept".into());
        }
        let me = label(member);
        if me.is_empty() {
            return Err("your name makes no network name".into());
        }
        let settings = serde_json::json!({
            "id": ask.id,
            "name": ask.name,
            "os": ask.os_word(),
            "cpuMillis": ask.cpu_millis,
            "memory": ask.memory,
            "rootBytes": ask.root_bytes,
            "homeBytes": ask.home_bytes,
            "where": ask.place,
            "nested": false,
            "networks": [{ "network": member_network(owner), "node": format!("{}.{me}", ask.name) }],
        });
        self.push(on.id, &on.key, serde_json::json!({ "do": "create", "settings": settings, "user": ask.user, "ssh_keys": ask.ssh_keys }), now)?;
        self.push(on.id, &on.key, serde_json::json!({ "do": "start", "id": ask.id }), now)?;
        self.kept.insert(
            ask.id.clone(),
            Kept {
                owner: owner_hex,
                name: ask.name.clone(),
                os: ask.os_word().to_string(),
                image: ask.image.clone(),
                res: ask.res(),
                mine_only: ask.place == "myHardwareOnly",
                ours: on.ours,
                box_id: on.id,
                box_key: on.key.clone(),
                running: true,
                trashed: 0,
                unmade: false,
                purging: false,
                closing: false,
                trashed_by_close: false,
                closing_confirmed: false,
                failed: String::new(),
                root_bytes: ask.root_bytes,
                home_bytes: ask.home_bytes,
                kind: KIND_COMPUTER.into(),
                game: String::new(),
                chips: BTreeMap::new(),
                invites_seen: 0,
                resizing: None,
                resize_failed: false,
                renaming: None,
                rename_failed: String::new(),
                rename_again: None,
            },
        );
        Ok(())
    }

    /// The order waiting for this computer that its box has not answered
    /// yet, if any: what the member's page shows as under way
    pub fn pending(&self, id: &str, k: &Kept) -> Option<String> {
        let orders = self.boxes.get(&k.box_id.to_string())?;
        orders.waiting.iter().find_map(|w| {
            let v: serde_json::Value = serde_json::from_str(&w.order).ok()?;
            let of = v.get("id").or_else(|| v.get("settings").and_then(|s| s.get("id")))?;
            (of == id).then(|| v["do"].as_str().unwrap_or_default().to_string())
        })
    }

    /// What box `box_id`'s agent says of the orders it handed on: each
    /// answered one leaves the waiting, and a failure is kept on its
    /// computer, so the record never says running when its box could not
    /// start it. A purge its box did removes the computer. Returns whether
    /// anything changed (only then is anything written).
    pub fn outcomes(&mut self, box_id: u64, done: &[Done]) -> Result<bool, String> {
        if done.len() > MOST_DONE {
            return Err(format!("at most {MOST_DONE} outcomes at once"));
        }
        let Some(orders) = self.boxes.get_mut(&box_id.to_string()) else { return Ok(false) };
        let mut changed = false;
        for d in done {
            let Some(at) = orders.waiting.iter().position(|w| w.seq == d.seq) else { continue };
            let w = orders.waiting.remove(at);
            changed = true;
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&w.order) else { continue };
            let what = v["do"].as_str().unwrap_or_default();
            let id = v.get("id").or_else(|| v.get("settings").and_then(|s| s.get("id"))).and_then(|i| i.as_str()).unwrap_or_default();
            let Some(k) = self.kept.get_mut(id).filter(|k| k.box_id == box_id) else { continue };
            if what == "rename" {
                // not known: asked again after a while, both names held
                if d.unknown {
                    k.rename_again = Some((0, w.order));
                    continue;
                }
                let Some(before) = k.renaming.take() else { continue };
                let gone = match &d.error {
                    None => before,
                    Some(e) => {
                        k.rename_failed = refusal(e);
                        std::mem::replace(&mut k.name, before)
                    }
                };
                self.renamed.push(Renamed { owner: k.owner.clone(), name: k.name.clone(), gone, box_key: k.box_key.clone(), trashed: k.trashed != 0 });
                continue;
            }
            match &d.error {
                None if what == "purge" => {
                    self.kept.remove(id);
                }
                None => {
                    if what == "resize" {
                        k.resizing = None;
                        k.resize_failed = false;
                    }
                    // a refused resize stays told until one succeeds
                    if !k.resize_failed {
                        k.failed.clear();
                    }
                    k.unmade = false;
                    if what == "delete" && v["closing"] == true && k.closing {
                        k.closing_confirmed = true;
                    }
                    // its box runs it now, unless a later order is on its way
                    let later = orders.waiting.iter().any(|w| w.order.contains(&format!("\"{id}\"")));
                    if what == "start" && !later {
                        k.running = true;
                    }
                }
                Some(e) => {
                    k.failed = refusal(e);
                    match what {
                        // only the box's own refusal says it was not made
                        "create" if !d.unknown => {
                            k.unmade = true;
                            k.running = false;
                        }
                        // whether it runs is not known: never said to, unless
                        // another start of it waits, which may yet run it:
                        // its room stays held till that one answers
                        "create" | "start" => k.running &= orders.waits(id, &["start"]),
                        "purge" => {
                            k.purging = false;
                            // a closed purge the box cannot do as things are
                            // (it never noted the close, or it is not in
                            // Trash): the closing delete goes again first.
                            // Any other refusal (signed time not there yet,
                            // or not reached) keeps the start the box noted:
                            // the purge alone is asked again
                            if v["closed"] == true && (k.failed.contains("never heard of the close") || k.failed.contains("not in Trash")) {
                                k.closing_confirmed = false;
                            }
                        }
                        // a close's Trash refused: sent again at the next call
                        "delete" if v["closing"] == true => {
                            k.closing_confirmed = false;
                        }
                        // the sizes before are what its box keeps: put back
                        // (never more than was charged meanwhile, the larger
                        // of both, so nothing needs admitting again)
                        // an unknown outcome keeps both sizes held
                        "resize" if !d.unknown => {
                            if let Some(b) = k.resizing.take() {
                                k.res = b.res;
                                k.root_bytes = b.root_bytes;
                                k.home_bytes = b.home_bytes;
                            }
                            k.resize_failed = true;
                            self.refused_resizes.insert(id.to_string());
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(changed)
    }

    /// After a box's outcomes: the names it answered for, for the engine to
    /// put the network right by. One it could not say is asked again, not
    /// at once: both names are held meanwhile
    pub fn settle_names(&mut self, now: u64) -> Vec<Renamed> {
        for (at, _) in self.kept.values_mut().filter_map(|k| k.rename_again.as_mut()) {
            if *at == 0 {
                *at = now + ASK_AGAIN;
            }
        }
        std::mem::take(&mut self.renamed)
    }

    /// The new names due to be asked again, each as a fresh order: a box
    /// takes none below the last it took, so one is never kept back in its
    /// place while later orders go out
    fn names_again(&mut self, now: u64) {
        let due: Vec<_> = self.kept.values_mut()
            .filter(|k| k.rename_again.as_ref().is_some_and(|(at, _)| *at != 0 && *at <= now))
            .filter_map(|k| Some((k.box_id, k.box_key.clone(), k.rename_again.take()?.1)))
            .collect();
        for (box_id, box_key, order) in due {
            if let Ok(order) = serde_json::from_str(&order) {
                self.push_with(box_id, &box_key, order, true, now);
            }
        }
    }

    /// The member starts, stops, restarts, rebuilds (a new system disk,
    /// /home kept) or deletes (to the box's Trash) one of
    /// their computers, restores one from Trash (stopped) or purges it
    /// (its disks, key and user freed on its box, then forgotten once the
    /// box says so). Returns it as kept now.
    pub fn change(&mut self, owner: &[u8; 32], id: &str, what: &str, now: u64) -> Result<Kept, String> {
        self.change_kind(owner, id, what, KIND_COMPUTER, now)
    }

    /// `change` of a thing of `kind`: computers' asks never reach a game
    /// server, nor game servers' a computer
    pub(crate) fn change_kind(&mut self, owner: &[u8; 32], id: &str, what: &str, kind: &str, now: u64) -> Result<Kept, String> {
        let owner_hex = hex::encode(owner);
        let k = self.kept.get(id).filter(|k| k.owner == owner_hex && k.kind == kind).cloned().ok_or("no computer of yours by that id")?;
        if k.purging {
            return Err("that computer is being purged".into());
        }
        let in_trash = k.trashed != 0;
        let (running, trashed, purging) = match what {
            "start" | "stop" | "delete" | "restart" | "rebuild" if in_trash => return Err("that computer is in Trash".into()),
            "restart" | "rebuild" if k.unmade => return Err("its box could not make it: delete it and make another".into()),
            // stopped and started again, as one ask
            "restart" => {
                let waiting = self.boxes.get(&k.box_id.to_string()).map_or(0, |o| o.waiting.iter().filter(|w| w.live(now)).count());
                if waiting + 2 > MOST_WAITING {
                    return Err("that box has as many orders waiting as it takes; try again later".into());
                }
                self.push(k.box_id, &k.box_key, serde_json::json!({ "do": "stop", "id": id }), now)?;
                self.push(k.box_id, &k.box_key, serde_json::json!({ "do": "start", "id": id }), now)?;
                let k = Kept { running: true, ..k };
                self.kept.insert(id.to_string(), k.clone());
                return Ok(k);
            }
            // a new system disk from its image, /home kept; started again
            // by its box if it ran
            "rebuild" => {
                self.push(k.box_id, &k.box_key, serde_json::json!({ "do": "rebuild", "id": id, "wipe": false }), now)?;
                return Ok(k);
            }
            "restore" | "purge" if !in_trash => return Err("that computer is not in Trash".into()),
            // only a restore of the account takes a close's Trash back
            "restore" if k.closing => return Err("its account is closed: restore the account".into()),
            "start" if k.unmade => return Err("its box could not make it: delete it and make another".into()),
            "restore" if k.unmade => return Err("its box could not make it: purge it".into()),
            "start" => (true, 0, false),
            "stop" => (false, 0, false),
            "delete" => (false, now.max(1), false),
            "restore" => (false, 0, false),
            "purge" => (false, k.trashed, true),
            _ => return Err("start, stop, restart, rebuild, delete, restore or purge".into()),
        };
        // a purge always goes to the box, whatever was said of the
        // computer: one it never made answers that it has none, which is
        // what was ordered; it is forgotten only once the box says so
        if !k.unmade || what == "purge" {
            self.push(k.box_id, &k.box_key, serde_json::json!({ "do": what, "id": id }), now)?;
        }
        let k = Kept { running, trashed, purging, ..k };
        self.kept.insert(id.to_string(), k.clone());
        Ok(k)
    }

    // whether an order for computer `id` with `what` (and `flag`, if any)
    // still waits for its box: one lost on the way goes after WAIT, and is
    // sent again then
    fn waiting(&self, k: &Kept, id: &str, what: &str, flag: Option<&str>) -> bool {
        self.boxes.get(&k.box_id.to_string()).is_some_and(|o| o.waiting.iter().any(|w| {
            serde_json::from_str::<serde_json::Value>(&w.order).is_ok_and(|v| {
                v["id"] == id && v["do"] == what && flag.is_none_or(|f| v[f] == true)
            })
        }))
    }

    /// A closed account's computers (accounts.md, Closing an account): each
    /// put in its box's Trash (one there already stays), the box noting by
    /// signed time when it first heard. Sent again until its box says it took
    /// it, whenever none waits. The close's first sight here is kept, for
    /// the purge.
    pub fn close_owner(&mut self, owner: &[u8; 32], index: u64, now: u64) {
        let owner_hex = hex::encode(owner);
        match self.closed_seen.get(&owner_hex) {
            Some((i, _)) if *i == index => {}
            _ => {
                self.closed_seen.insert(owner_hex.clone(), (index, now));
            }
        }
        let ids: Vec<String> = self.kept.iter().filter(|(_, k)| k.owner == owner_hex && !k.closing_confirmed && !k.purging).map(|(id, _)| id.clone()).collect();
        for id in ids {
            let k = self.kept[&id].clone();
            if self.waiting(&k, &id, "delete", Some("closing")) {
                continue;
            }
            if self.push(k.box_id, &k.box_key, serde_json::json!({ "do": "delete", "id": id, "closing": true }), now).is_err() {
                continue;
            }
            let by_close = k.trashed_by_close || k.trashed == 0;
            let trashed = if k.trashed == 0 { now.max(1) } else { k.trashed };
            self.kept.insert(id, Kept { running: false, trashed, closing: true, trashed_by_close: by_close, ..k });
        }
    }

    /// The account restored: what its close put in Trash comes back, stopped
    pub fn reopen_owner(&mut self, owner: &[u8; 32], now: u64) {
        let owner_hex = hex::encode(owner);
        if self.closed_seen.remove(&owner_hex).is_none() {
            return;
        }
        let ids: Vec<String> = self.kept.iter().filter(|(_, k)| k.owner == owner_hex && k.closing && !k.purging).map(|(id, _)| id.clone()).collect();
        for id in ids {
            let k = self.kept[&id].clone();
            let cleared = Kept { closing: false, trashed_by_close: false, closing_confirmed: false, ..k.clone() };
            if k.trashed_by_close && self.push(k.box_id, &k.box_key, serde_json::json!({ "do": "restore", "id": id }), now).is_ok() {
                self.kept.insert(id, Kept { trashed: 0, ..cleared });
            } else {
                self.kept.insert(id, cleared);
            }
        }
    }

    /// An expired account's computers purged on their boxes (disks, key and
    /// user freed), once this controller saw the close CLOSE_SECONDS ago by
    /// its own clock and the box took the closing delete; each box purges
    /// only once signed time agrees too, else it refuses and is asked again.
    /// Sent again whenever none waits. Returns how many were sent off.
    pub fn purge_owner(&mut self, owner: &[u8; 32], now: u64) -> usize {
        let owner_hex = hex::encode(owner);
        let Some((_, seen)) = self.closed_seen.get(&owner_hex).copied() else { return 0 };
        if now < seen.saturating_add(commonty_accounts_worker::closing::CLOSE_SECONDS) {
            return 0;
        }
        let ids: Vec<String> = self.kept.iter().filter(|(_, k)| k.owner == owner_hex && k.closing_confirmed).map(|(id, _)| id.clone()).collect();
        let mut sent = 0;
        for id in ids {
            let k = self.kept[&id].clone();
            if self.waiting(&k, &id, "purge", None) {
                continue;
            }
            if self.push(k.box_id, &k.box_key, serde_json::json!({ "do": "purge", "id": id, "closed": true }), now).is_err() {
                continue;
            }
            self.kept.insert(id, Kept { purging: true, ..k });
            sent += 1;
        }
        sent
    }

    /// A ban's terminal purge (an admin's signed decision, accounts.md,
    /// Bans): every computer of the account put in Trash and purged at once.
    /// Sent again whenever none waits. Returns how many were sent off.
    pub fn purge_banned(&mut self, owner: &[u8; 32], now: u64) -> usize {
        let owner_hex = hex::encode(owner);
        let ids: Vec<String> = self.kept.iter().filter(|(_, k)| k.owner == owner_hex).map(|(id, _)| id.clone()).collect();
        let mut sent = 0;
        for id in ids {
            let k = self.kept[&id].clone();
            if self.waiting(&k, &id, "purge", None) {
                continue;
            }
            if k.trashed == 0 && !k.unmade && !self.waiting(&k, &id, "delete", None)
                && self.push(k.box_id, &k.box_key, serde_json::json!({ "do": "delete", "id": id }), now).is_err()
            {
                continue;
            }
            let trashed = if k.trashed == 0 { now.max(1) } else { k.trashed };
            if self.push(k.box_id, &k.box_key, serde_json::json!({ "do": "purge", "id": id }), now).is_err() {
                self.kept.insert(id, Kept { running: false, trashed, ..k });
                continue;
            }
            self.kept.insert(id, Kept { running: false, trashed, purging: true, ..k });
            sent += 1;
        }
        sent
    }

    /// The orders waiting for box `box_id` past `after`, oldest first,
    /// signed afresh for it
    pub fn answer(&self, box_id: u64, after: u64, fleet: &str, epoch: u64, now: u64, signer: &ed25519_dalek::SigningKey) -> Result<Vec<Envelope>, String> {
        let Some(orders) = self.boxes.get(&box_id.to_string()) else { return Ok(vec![]) };
        orders
            .waiting
            .iter()
            .filter(|w| w.seq > after && w.live(now))
            .take(MOST_ANSWER)
            .map(|w| {
                Envelope {
                    fleet: fleet.to_string(),
                    audience: format!("compute/box/{box_id}"),
                    sender: 0,
                    epoch,
                    sequence: w.seq,
                    expires: now + SIGNED_FOR,
                    operation: OPERATION.into(),
                    payload: w.order.clone(),
                    signature: String::new(),
                }
                .sign(signer)
            })
            .collect()
    }

    /// Computers on a box out of placement stay kept (its owner may bring it
    /// back); orders past waiting go
    pub fn forget(&mut self, now: u64) {
        let kept = &self.kept;
        for (b, o) in self.boxes.iter_mut() {
            o.waiting.retain(|w| w.live(now));
            // a stop that waits for good goes once its server is no longer
            // kept on that box (purged, or never made there)
            o.waiting.retain(|w| {
                !w.durable
                    || serde_json::from_str::<serde_json::Value>(&w.order)
                        .ok()
                        .and_then(|v| v["id"].as_str().map(String::from))
                        .is_some_and(|id| kept.get(&id).is_some_and(|k| k.box_id.to_string() == *b))
            });
        }
        self.settle_resizes(now);
        self.names_again(now);
        self.boxes.retain(|_, o| !o.waiting.is_empty() || o.seq != 0);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const SSH: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri";

    pub fn ask(id: &str, name: &str) -> Ask {
        Ask {
            id: id.into(),
            name: name.into(),
            os: "nixos".into(),
            image: None,
            cpu_millis: 1000,
            memory: 2 * GIB,
            root_bytes: 8 * GIB,
            home_bytes: GIB,
            place: "any".into(),
            user: "dana".into(),
            ssh_keys: vec![SSH.into()],
        }
    }

    pub fn cand(id: u64, ours: bool, genuine: bool) -> Candidate {
        Candidate {
            id,
            key: hex::encode([id as u8; 32]),
            name: format!("home{id}"),
            active: true,
            ours,
            genuine,
            capabilities: vec!["compute".into(), "compute-cpu:2000".into(), "compute-memory:3072".into()],
            kvm: true,
            images: vec!["nixos".into()],
            jobs: Res::default(),
        }
    }

    // a new name is the computer's at once, the one before kept beside it
    // until its box answers: taken, refused, or not known (asked again)
    #[test]
    fn a_new_name_holds_both_until_its_box_answers() {
        let (me, id) = (hex::encode([1; 32]), "0123456789abcdef");
        let mut c = Computers::default();
        c.create(&[1; 32], "Alice", &ask(id, "dev"), &cand(1, true, false), 100).unwrap();
        c.create(&[1; 32], "Alice", &ask("1123456789abcdef", "other"), &cand(1, true, false), 100).unwrap();
        for bad in ["", "Work", "a--b", "other"] {
            assert!(c.rename(&[1; 32], "Alice", id, bad, 100).is_err(), "{bad:?}");
        }
        assert!(c.rename(&[2; 32], "Bob", id, "work", 100).is_err(), "not theirs");
        assert!(c.kept[id].renaming.is_none() && c.rename(&[1; 32], "Alice", id, "dev", 100).unwrap().renaming.is_none(), "its own name changes nothing");
        let last = |c: &Computers| c.boxes["1"].waiting.last().unwrap().clone();
        let k = c.rename(&[1; 32], "Alice", id, "work", 100).unwrap();
        assert_eq!((k.name.as_str(), k.renaming.as_deref()), ("work", Some("dev")));
        assert_eq!(c.pending("1123456789abcdef", &c.kept["1123456789abcdef"]).as_deref(), Some("create"));
        let w = last(&c);
        let o: serde_json::Value = serde_json::from_str(&w.order).unwrap();
        assert_eq!((o["do"].as_str(), o["networks"][0]["node"].as_str()), (Some("rename"), Some("work.alice")));
        assert!(w.live(100 + 10 * WAIT), "never lost on the way");
        // neither name is another's meanwhile, nor is a second one taken
        assert!(c.create(&[1; 32], "Alice", &ask("2123456789abcdef", "dev"), &cand(1, true, false), 100).is_err());
        assert!(c.rename(&[1; 32], "Alice", id, "third", 100).is_err());
        // not known: asked again, later, and past an order that went out
        // meanwhile, which its box has taken
        assert!(c.outcomes(1, &[Done { seq: w.seq, error: Some("outcome unknown".into()), unknown: true }]).unwrap());
        assert_eq!(c.settle_names(200), vec![]);
        c.change(&[1; 32], id, "stop", 250).unwrap();
        let stop = last(&c).seq;
        c.outcomes(1, &[Done { seq: stop, error: None, unknown: false }]).unwrap();
        c.settle_names(251);
        let key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
        let asked = |c: &Computers, now| c.answer(1, stop, &hex::encode([5; 32]), 1, now, &key).unwrap().len();
        c.forget(200 + ASK_AGAIN - 1);
        assert_eq!(asked(&c, 200 + ASK_AGAIN - 1), 0);
        c.forget(200 + ASK_AGAIN);
        assert_eq!(asked(&c, 200 + ASK_AGAIN), 1);
        let w = last(&c);
        assert!(w.seq > stop && w.order.contains("rename") && c.kept[id].rename_again.is_none(), "{w:?}");
        c.change(&[1; 32], id, "start", 200 + ASK_AGAIN).unwrap();
        // taken: the old name goes
        c.outcomes(1, &[Done { seq: w.seq, error: None, unknown: false }]).unwrap();
        let r = c.settle_names(300);
        assert_eq!((r[0].name.as_str(), r[0].gone.as_str(), r[0].owner == me), ("work", "dev", true));
        assert_eq!((c.kept[id].name.as_str(), &c.kept[id].renaming), ("work", &None));
        // refused: back to it, said apart from a computer that failed
        c.rename(&[1; 32], "Alice", id, "third", 300).unwrap();
        c.outcomes(1, &[Done { seq: last(&c).seq, error: Some("no place\n for it".into()), unknown: false }]).unwrap();
        let r = c.settle_names(300);
        assert_eq!((r[0].name.as_str(), r[0].gone.as_str()), ("work", "third"));
        let k = &c.kept[id];
        assert_eq!((k.name.as_str(), k.rename_failed.as_str(), k.failed.as_str(), k.running), ("work", "no place for it", "", true));
        // kept before names could change, and one in Trash keeps its name
        assert!(!serde_json::to_string(&c.kept["1123456789abcdef"]).unwrap().contains("rename"));
        c.change(&[1; 32], id, "delete", 300).unwrap();
        assert!(c.rename(&[1; 32], "Alice", id, "fourth", 300).is_err());
    }

    // what CI jobs placed on a box hold is no computer's to have; a box whose
    // room shrank keeps its computers running and takes no new one
    #[test]
    fn computers_and_jobs_share_one_room() {
        let mut c = Computers::default();
        let p = Policy::default();
        let me = hex::encode([1; 32]);
        let mut on = cand(1, true, false);
        on.jobs = Res { cpu_millis: 1000, memory: 2 * GIB };
        let a = ask("0123456789abcdef", "dev");
        assert_eq!(c.choose(&me, &a, std::slice::from_ref(&on), &p).map(|b| b.id), Err(NO_ROOM.into()));
        on.jobs = Res::default();
        c.create(&[1; 32], "Alice", &a, &on, 100).unwrap();
        assert_eq!(c.held_by_box()[&1], Res { cpu_millis: 1000, memory: 2 * GIB + OVERHEAD });
        on.capabilities = vec!["compute".into(), "compute-cpu:500".into(), "compute-memory:1024".into()];
        assert!(c.choose(&me, &ask("1123456789abcdef", "two"), std::slice::from_ref(&on), &p).is_err());
        assert!(c.kept["0123456789abcdef"].running);
        assert!(c.room(&me, false, "nixos", std::slice::from_ref(&on), &p).is_none());
        // stopped, it starts again only where there is room for it
        let id = "0123456789abcdef";
        c.change(&[1; 32], id, "stop", 101).unwrap();
        // an older release is not asked here: the box itself refuses
        assert!(c.may_start(id, std::slice::from_ref(&on)).is_ok());
        on.capabilities.push("compute-shared".into());
        assert!(c.may_start(id, std::slice::from_ref(&on)).is_err());
        assert!(c.may_start(id, &[cand(1, true, false)]).is_ok());
    }

    // a member with a box may run that much elsewhere, less all they run
    #[test]
    fn a_whole_box_of_ones_own_may_run_elsewhere_less_what_runs_at_home() {
        let mut c = Computers::default();
        let p = Policy::default();
        let me = hex::encode([1; 32]);
        let big = Res { cpu_millis: 8000, memory: 32 * GIB };
        assert_eq!(c.free_elsewhere(&me, &p, None), p.always_on);
        c.allowances.insert(me.clone(), Counted { all: big, boxes: [1].into(), own: big });
        assert_eq!(c.free_elsewhere(&me, &p, None), big);
        let mut home = cand(1, true, false);
        home.capabilities = vec!["compute".into(), "compute-cpu:6000".into(), "compute-memory:24576".into()];
        c.create(&[1; 32], "Alice", &ask("0123456789abcdef", "dev"), &home, 100).unwrap();
        assert_eq!(c.free_elsewhere(&me, &p, None), big.less(Res { cpu_millis: 1000, memory: 2 * GIB }));
        // the box stops counting: what runs stays running, and nothing new
        // goes past what is left
        // and what runs on it is not held against the least, which every
        // member has elsewhere
        c.allowances.insert(me.clone(), Counted { all: p.always_on, ..Default::default() });
        assert_eq!(c.free_elsewhere(&me, &p, None), p.always_on);
        assert!(c.kept["0123456789abcdef"].running);
    }

    // a box of 8 cores and 32 GB that gives computers 6 and 24
    fn own(id: u64) -> Candidate {
        let mut b = cand(id, true, false);
        b.capabilities = ["compute", "compute-cpu:6000", "compute-memory:24576", "box-cpu:8000", "box-memory:32768"].map(String::from).into();
        b
    }

    fn reserve(n: u8, cpu_millis: u64, memory: u64) -> Ask {
        Ask { place: "myHardwareOnly".into(), cpu_millis, memory, ..ask(&format!("{n}123456789abcdef"), &format!("c{n}")) }
    }

    /// The member's boxes, as the engine counts them
    fn has(c: &mut Computers, boxes: &[Candidate]) {
        let own = boxes.iter().filter_map(|b| size_of(&b.capabilities)).fold(Res::default(), Res::add);
        c.allowances.insert(hex::encode([1; 32]), Counted { all: own, boxes: boxes.iter().map(|b| b.id).collect(), own });
    }

    fn put(c: &mut Computers, p: &Policy, a: &Ask, boxes: &[Candidate]) -> Result<u64, String> {
        let on = c.choose(&hex::encode([1; 32]), a, boxes, p)?.clone();
        c.create(&[1; 32], "Alice", a, &on, 100)?;
        Ok(on.id)
    }

    // half of the whole machine, not of what it gives computers; what Any box
    // puts there does not count
    #[test]
    fn my_hardware_only_reserves_half_of_one_box() {
        let (mut c, p, me) = (Computers::default(), Policy::default(), hex::encode([1; 32]));
        let one = [own(1)];
        has(&mut c, &one);
        put(&mut c, &p, &ask("0123456789abcdef", "anywhere"), &one).unwrap();
        assert_eq!(c.room(&me, true, "nixos", &one, &p).unwrap().0, Res { cpu_millis: 4000, memory: 16 * GIB });
        for more in [reserve(1, 4250, 16 * GIB), reserve(1, 4000, 16 * GIB + (1 << 20))] {
            assert_eq!(c.choose(&me, &more, &one, &p).unwrap_err(), MOST_RESERVED);
        }
        put(&mut c, &p, &reserve(1, 4000, 16 * GIB), &one).unwrap();
        assert!(c.room(&me, true, "nixos", &one, &p).is_none());
        assert_eq!(put(&mut c, &p, &reserve(2, 250, GIB / 2), &one).unwrap_err(), MOST_RESERVED);
    }

    // one total for all their boxes: half of the sum, however it is split,
    // and on one box no more than its room
    #[test]
    fn the_half_is_of_all_their_boxes_together() {
        let p = Policy::default();
        let small = || {
            let mut b = own(2);
            b.capabilities = ["compute", "compute-cpu:3000", "compute-memory:10240", "box-cpu:4000", "box-memory:16384"].map(String::from).into();
            b
        };
        // two equal: 16 cores, so 8, of which 6 are one box's room
        let (mut c, two) = (Computers::default(), [own(1), own(2)]);
        has(&mut c, &two);
        assert!(put(&mut c, &p, &reserve(1, 6250, GIB), &two).unwrap_err().starts_with("the most one computer can take on home"));
        let first = put(&mut c, &p, &reserve(1, 6000, 12 * GIB), &two).unwrap();
        assert_ne!(put(&mut c, &p, &reserve(2, 2000, 20 * GIB), &two).unwrap(), first);
        assert_eq!(put(&mut c, &p, &reserve(3, 250, GIB / 2), &two).unwrap_err(), MOST_RESERVED);
        // unequal: 12 cores and 48 GB, so 6 and 24
        let (mut c, unequal) = (Computers::default(), [own(1), small()]);
        has(&mut c, &unequal);
        assert_eq!(put(&mut c, &p, &reserve(1, 6000, 22 * GIB), &unequal).unwrap(), 1);
        assert_eq!(put(&mut c, &p, &reserve(2, 250, 4 * GIB), &unequal).unwrap_err(), MOST_RESERVED);
        assert_eq!(c.reservable(&hex::encode([1; 32]), None, &p), Res { cpu_millis: 0, memory: 2 * GIB });
    }

    // a box that shrinks or leaves: what runs stays, nothing new is reserved
    #[test]
    fn a_reservation_above_the_limit_stays() {
        let (mut c, p) = (Computers::default(), Policy::default());
        let one = [own(1)];
        has(&mut c, &one);
        let half = reserve(1, 4000, 16 * GIB);
        put(&mut c, &p, &half, &one).unwrap();
        let mut smaller = own(1);
        smaller.capabilities = ["compute", "compute-cpu:5000", "compute-memory:18432", "box-cpu:6000", "box-memory:24576"].map(String::from).into();
        let small = [smaller];
        has(&mut c, &small);
        assert_eq!(put(&mut c, &p, &reserve(2, 250, GIB / 2), &small).unwrap_err(), MOST_RESERVED);
        has(&mut c, &[]);
        assert!(put(&mut c, &p, &reserve(2, 250, GIB / 2), &[]).is_err());
        assert!(c.kept[&half.id].running);
    }

    // Trash reserves nothing, so a restore reserves again, and is refused
    // where it no longer fits: it waits in Trash until it does
    #[test]
    fn a_restore_never_takes_the_reservations_past_the_half() {
        let (mut c, p, me) = (Computers::default(), Policy::default(), hex::encode([1; 32]));
        let one = [own(1)];
        has(&mut c, &one);
        let (first, second) = (reserve(1, 4000, 16 * GIB), reserve(2, 4000, 16 * GIB));
        put(&mut c, &p, &first, &one).unwrap();
        c.change(&[1; 32], &first.id, "delete", 101).unwrap();
        put(&mut c, &p, &second, &one).unwrap();
        assert_eq!(c.may_change(&me, &first.id, "restore", &one, &p).unwrap_err(), RESTORE_PAST_HALF);
        // another member's ask says nothing of it
        assert!(c.may_change("someone else", &first.id, "restore", &one, &p).is_ok());
        c.change(&[1; 32], &second.id, "delete", 102).unwrap();
        c.may_change(&me, &first.id, "restore", &one, &p).unwrap();
    }

    // the first of two starts ends unknown while the second still waits:
    // the box may run it yet, so its room is not another's
    #[test]
    fn a_start_still_on_its_way_holds_its_room() {
        let (mut c, p) = (Computers::default(), Policy::default());
        let one = [own(1)];
        has(&mut c, &one);
        let first = reserve(1, 4000, 4 * GIB);
        put(&mut c, &p, &first, &one).unwrap();
        c.change(&[1; 32], &first.id, "start", 101).unwrap();
        let seq: Vec<u64> = c.boxes["1"].waiting.iter().filter(|w| w.order.contains("\"start\"")).map(|w| w.seq).collect();
        assert_eq!(seq.len(), 2);
        let lost = |seq| Done { seq, error: Some("its service restarted".into()), unknown: true };
        c.outcomes(1, &[lost(seq[0])]).unwrap();
        assert!(c.kept[&first.id].running);
        assert_eq!(put(&mut c, &p, &Ask { place: "any".into(), ..reserve(2, 4000, GIB) }, &one).unwrap_err(), NO_ROOM);
        c.outcomes(1, &[lost(seq[1])]).unwrap();
        assert!(!c.kept[&first.id].running);
    }

    /// A box as its release signs it: the whole machine, and what of it
    /// computers get (os/services/compute/capability.nix)
    fn machine(id: u64, cores: u64, gib: u64) -> Candidate {
        let mut b = cand(id, true, false);
        let (cpu, memory) = ((cores * 3 / 4).max(1) * 1000, (1024 * gib * 3 / 4).min(1024 * (gib - 6)));
        b.capabilities = vec!["compute".into(), format!("compute-cpu:{cpu}"), format!("compute-memory:{memory}"), format!("box-cpu:{}", cores * 1000), format!("box-memory:{}", gib * 1024)];
        b
    }

    fn mine(boxes: Vec<Candidate>) -> (Computers, Policy, Vec<Candidate>) {
        let mut c = Computers::default();
        has(&mut c, &boxes);
        (c, Policy::default(), boxes)
    }

    // the limit is on the total alone: one computer may take all of it on one
    // box that has the room, and leave the others to the fleet
    #[test]
    fn one_computer_may_take_the_whole_half() {
        // 24 and 8 cores: 16
        let (mut c, p, b) = mine(vec![machine(1, 24, 128), machine(2, 8, 128)]);
        assert_eq!(put(&mut c, &p, &reserve(1, 16_000, GIB), &b).unwrap(), 1);
        for on in &b {
            assert_eq!(put(&mut c, &p, &reserve(2, 250, GIB / 2), std::slice::from_ref(on)).unwrap_err(), MOST_RESERVED);
        }
        // two of 24: 24 cores, 18 of them one box's room, the 6 left the other's
        let (mut c, p, b) = mine(vec![machine(1, 24, 128), machine(2, 24, 128)]);
        let e = put(&mut c, &p, &reserve(1, 19_000, GIB), &b).unwrap_err();
        assert!(e.contains(" is 18 cores and ") && e.ends_with("GB: choose less"), "{e}");
        let first = put(&mut c, &p, &reserve(1, 18_000, GIB), &b).unwrap();
        assert_ne!(put(&mut c, &p, &reserve(2, 6000, GIB), &b).unwrap(), first);
        assert_eq!(put(&mut c, &p, &reserve(3, 250, GIB / 2), &b).unwrap_err(), MOST_RESERVED);
        // one of 24: 12
        let (mut c, p, b) = mine(vec![machine(1, 24, 128)]);
        assert_eq!(put(&mut c, &p, &reserve(1, 13_000, GIB), &b).unwrap_err(), MOST_RESERVED);
        put(&mut c, &p, &reserve(1, 12_000, GIB), &b).unwrap();
    }

    // and the same of memory
    #[test]
    fn one_computer_may_take_the_whole_half_of_memory() {
        let mib = 1u64 << 20;
        // 64 and 16 GB: 40, on the box with room for 48
        let (mut c, p, b) = mine(vec![machine(1, 24, 64), machine(2, 8, 16)]);
        assert_eq!(put(&mut c, &p, &reserve(1, 1000, 40 * GIB), &b).unwrap(), 1);
        assert_eq!(put(&mut c, &p, &reserve(2, 250, GIB / 2), &b).unwrap_err(), MOST_RESERVED);
        // two of 32: 32, a box has room for 24 (its QEMU's own included)
        let (mut c, p, b) = mine(vec![machine(1, 8, 32), machine(2, 8, 32)]);
        let most = 24 * GIB - OVERHEAD;
        let e = put(&mut c, &p, &reserve(1, 1000, most + mib), &b).unwrap_err();
        assert!(e.contains("cores and 23.7 GB"), "{e}");
        let first = put(&mut c, &p, &reserve(1, 1000, most), &b).unwrap();
        assert_ne!(put(&mut c, &p, &reserve(2, 1000, 32 * GIB - most), &b).unwrap(), first);
        // one of 32: 16
        let (mut c, p, b) = mine(vec![machine(1, 8, 32)]);
        assert_eq!(put(&mut c, &p, &reserve(1, 1000, 16 * GIB + mib), &b).unwrap_err(), MOST_RESERVED);
        put(&mut c, &p, &reserve(1, 1000, 16 * GIB), &b).unwrap();
        // one of 12 keeps 6 for storage, whatever half of it says
        let (mut c, p, b) = mine(vec![machine(1, 8, 12)]);
        assert!(put(&mut c, &p, &reserve(1, 1000, 6 * GIB), &b).unwrap_err().contains("cores and 5.7 GB"));
        put(&mut c, &p, &reserve(1, 1000, 6 * GIB - OVERHEAD), &b).unwrap();
    }

    // taken room is said as that, whatever is reserved
    #[test]
    fn a_taken_box_has_no_room_right_now() {
        let (mut c, p, me) = (Computers::default(), Policy::default(), hex::encode([1; 32]));
        let b = own(1);
        has(&mut c, std::slice::from_ref(&b));
        let big = Ask { cpu_millis: 5000, memory: 20 * GIB, ..ask("0123456789abcdef", "big") };
        c.create(&[1; 32], "Alice", &big, &b, 100).unwrap();
        assert_eq!(c.choose(&me, &reserve(1, 2000, 8 * GIB), std::slice::from_ref(&b), &p).unwrap_err(), NO_ROOM);
    }

    #[test]
    fn a_box_that_may_run_it_and_has_room() {
        let c = Computers::default();
        let p = Policy::default();
        let a = ask("0123456789abcdef", "dev");
        let mut plain = cand(1, false, true);
        plain.capabilities = vec![];
        assert!(c.choose("o", &a, &[plain], &p).is_err(), "no compute capability");
        let mut noimg = cand(2, false, true);
        noimg.images = vec![];
        assert!(c.choose("o", &a, std::slice::from_ref(&noimg), &p).unwrap_err().contains("image"));
        let stranger = cand(3, false, false);
        assert!(c.choose("o", &a, std::slice::from_ref(&stranger), &p).is_err(), "another member's unattested box");
        let fleet = cand(4, false, true);
        let mine = cand(5, true, false);
        assert_eq!(c.choose("o", &a, &[fleet.clone(), mine.clone()], &p).unwrap().id, 5, "the member's own first");
        let only = Ask { place: "myHardwareOnly".into(), ..a.clone() };
        assert!(c.choose("o", &only, std::slice::from_ref(&fleet), &p).is_err(), "my hardware only never leaves");
        // 3 GiB holds one 2 GiB computer and its QEMU, not two
        let mut c = c;
        c.create(&[1; 32], "Alice", &a, &fleet, 100).unwrap();
        assert!(c.choose(&hex::encode([1u8; 32]), &ask("1123456789abcdef", "two"), std::slice::from_ref(&fleet), &p).unwrap_err().contains("room"));
        // stopped, it takes no room
        c.change(&[1; 32], "0123456789abcdef", "stop", 101).unwrap();
        let two = ask("1123456789abcdef", "two");
        let other = Policy { always_on: Res { cpu_millis: 1000, memory: 4 * GIB }, ..p.clone() };
        assert!(c.choose(&hex::encode([1u8; 32]), &two, std::slice::from_ref(&fleet), &other).unwrap_err().contains("allowance"));
        assert!(c.choose(&hex::encode([1u8; 32]), &two, std::slice::from_ref(&fleet), &p).is_ok());
    }

    #[test]
    fn orders_take_the_next_count_and_are_signed_afresh() {
        let signer = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        let mut c = Computers::default();
        let on = cand(4, false, true);
        let a = ask("0123456789abcdef", "dev");
        c.create(&[1; 32], "Alice B", &a, &on, 100).unwrap();
        assert!(c.create(&[1; 32], "Alice B", &a, &on, 100).is_err(), "the same id twice");
        assert!(c.create(&[1; 32], "Alice B", &ask("1123456789abcdef", "dev"), &on, 100).is_err(), "the same name twice");
        assert!(c.changed.contains(&on.key));
        let fleet = hex::encode([6u8; 32]);
        let got = c.answer(4, 0, &fleet, 1, 200, &signer).unwrap();
        assert_eq!(got.len(), 2);
        assert!(got[0].sequence < got[1].sequence && got[0].sequence >= 100_000);
        let vk = hex::encode(signer.verifying_key().to_bytes());
        for e in &got {
            e.verify(&vk, &fleet, "compute/box/4", 200).unwrap();
            assert!(e.verify(&vk, &fleet, "compute/box/4", 200 + SIGNED_FOR + 1).is_err());
        }
        let create: serde_json::Value = serde_json::from_str(&got[0].payload).unwrap();
        assert_eq!(create["do"], "create");
        assert_eq!(create["settings"]["networks"][0]["node"], "dev.alice-b");
        assert_eq!(create["settings"]["networks"][0]["network"], member_network(&[1; 32]));
        // past the last handed on
        assert_eq!(c.answer(4, got[0].sequence, &fleet, 1, 200, &signer).unwrap().len(), 1);
        assert!(c.answer(5, 0, &fleet, 1, 200, &signer).unwrap().is_empty());
        // someone else's computer is not theirs to stop
        assert!(c.change(&[2; 32], "0123456789abcdef", "stop", 300).is_err());
        let k = c.change(&[1; 32], "0123456789abcdef", "delete", 300).unwrap();
        assert!(k.trashed > 0 && !k.running);
        assert!(c.change(&[1; 32], "0123456789abcdef", "start", 301).is_err(), "in Trash");
        // a day on, the orders are gone; the count stays
        c.forget(300 + WAIT + 1);
        assert!(c.answer(4, 0, &fleet, 1, 300 + WAIT + 1, &signer).unwrap().is_empty());
        assert!(c.boxes["4"].seq > got[1].sequence);
    }

    #[test]
    fn the_box_says_what_came_of_each_order() {
        let signer = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        let fleet = hex::encode([6u8; 32]);
        let mut c = Computers::default();
        let on = cand(4, false, true);
        let me = [1u8; 32];
        c.create(&me, "Alice", &ask("0123456789abcdef", "dev"), &on, 100).unwrap();
        c.create(&me, "Alice", &ask("1123456789abcdef", "two"), &on, 100).unwrap();
        let got = c.answer(4, 0, &fleet, 1, 200, &signer).unwrap();
        let (k, _) = (c.kept["0123456789abcdef"].clone(), ());
        assert_eq!(c.pending("0123456789abcdef", &k).as_deref(), Some("create"));
        // the first made and started; the second's start failed on the box
        let done = |seq, error: Option<&str>| Done { seq, error: error.map(String::from), unknown: false };
        assert!(c.outcomes(4, &[done(got[0].sequence, None), done(got[1].sequence, None)]).unwrap());
        assert_eq!(c.pending("0123456789abcdef", &k), None);
        assert!(c.kept["0123456789abcdef"].running);
        let rest = c.answer(4, got[1].sequence, &fleet, 1, 200, &signer).unwrap();
        assert_eq!(rest.len(), 2);
        let long = "x".repeat(500);
        assert!(c.outcomes(4, &[done(rest[0].sequence, None), done(rest[1].sequence, Some(&long))]).unwrap());
        let two = &c.kept["1123456789abcdef"];
        assert!(!two.running && !two.unmade && two.failed.len() == FAILED_MAX, "never running when its box could not start it");
        // said again, or of another box's order, it changes nothing
        assert!(!c.outcomes(4, &[done(rest[1].sequence, Some("again"))]).unwrap());
        assert!(!c.outcomes(5, &[done(rest[1].sequence, None)]).unwrap());
        assert!(c.outcomes(4, &vec![done(1, None); MOST_DONE + 1]).is_err());
        // a start that works clears the failure
        c.change(&me, "1123456789abcdef", "start", 300).unwrap();
        let s = c.answer(4, rest[1].sequence, &fleet, 1, 300, &signer).unwrap();
        c.outcomes(4, &[done(s[0].sequence, None)]).unwrap();
        assert!(c.kept["1123456789abcdef"].failed.is_empty() && c.kept["1123456789abcdef"].running);
    }

    #[test]
    fn a_computer_its_box_could_not_make() {
        let signer = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        let fleet = hex::encode([6u8; 32]);
        let mut c = Computers::default();
        let on = cand(4, false, true);
        let me = [1u8; 32];
        let id = "0123456789abcdef";
        let done = |seq, error: Option<&str>, unknown| Done { seq, error: error.map(String::from), unknown };
        c.create(&me, "Alice", &ask(id, "dev"), &on, 100).unwrap();
        let got = c.answer(4, 0, &fleet, 1, 200, &signer).unwrap();
        // the box never answered the create and its status said nothing:
        // not known to be unmade, and never said to run
        c.outcomes(4, &[done(got[0].sequence, Some("outcome unknown: timed out"), true), done(got[1].sequence, Some("outcome unknown: timed out"), true)]).unwrap();
        let k = &c.kept[id];
        assert!(!k.unmade && !k.running && k.failed.starts_with("outcome unknown"));
        // a start that works later: running, the failure gone
        c.change(&me, id, "start", 210).unwrap();
        let s = c.answer(4, got[1].sequence, &fleet, 1, 210, &signer).unwrap();
        c.outcomes(4, &[done(s[0].sequence, None, false)]).unwrap();
        assert!(c.kept[id].running && c.kept[id].failed.is_empty());

        // the box's own refusal of a create: unmade, nothing to start
        let two = "1123456789abcdef";
        c.create(&me, "Alice", &ask(two, "two"), &on, 220).unwrap();
        let got = c.answer(4, s[0].sequence, &fleet, 1, 220, &signer).unwrap();
        c.outcomes(4, &[done(got[0].sequence, Some("this box has no nixos image"), false), done(got[1].sequence, Some("no computer on this box"), false)]).unwrap();
        let k = &c.kept[two];
        assert!(k.unmade && !k.running && k.failed.contains("no computer"));
        assert!(c.change(&me, two, "start", 300).is_err(), "nothing to start");
        // a purge still goes to the box, and it is forgotten only once the
        // box says it holds nothing of it
        c.change(&me, two, "delete", 300).unwrap();
        assert!(c.change(&me, two, "restore", 301).is_err());
        let k = c.change(&me, two, "purge", 301).unwrap();
        assert!(k.purging);
        let p = c.answer(4, got[1].sequence, &fleet, 1, 302, &signer).unwrap();
        let v: serde_json::Value = serde_json::from_str(&p.last().unwrap().payload).unwrap();
        assert_eq!(v, serde_json::json!({ "do": "purge", "id": two }));
        assert!(c.kept.contains_key(two));
        c.outcomes(4, &[done(p.last().unwrap().sequence, None, false)]).unwrap();
        assert!(!c.kept.contains_key(two));

        // unmade is cleared when a later order of it succeeds
        let three = "2123456789abcdef";
        c.create(&me, "Alice", &ask(three, "three"), &on, 400).unwrap();
        let got = c.answer(4, p.last().unwrap().sequence, &fleet, 1, 400, &signer).unwrap();
        c.outcomes(4, &[done(got[0].sequence, Some("refused"), false)]).unwrap();
        assert!(c.kept[three].unmade);
        c.outcomes(4, &[done(got[1].sequence, None, false)]).unwrap();
        assert!(!c.kept[three].unmade && c.kept[three].running);
    }

    // what box 4 is asked from `from` on, and its answers to them all
    fn sent(c: &Computers, from: usize) -> Vec<serde_json::Value> {
        c.boxes["4"].waiting[from..].iter().map(|w| serde_json::from_str(&w.order).unwrap()).collect()
    }
    fn answer_all(c: &mut Computers, error: Option<&str>) {
        let done: Vec<Done> = c.boxes["4"].waiting.iter().map(|w| Done { seq: w.seq, error: error.map(String::from), unknown: false }).collect();
        for chunk in done.chunks(MOST_DONE) {
            c.outcomes(4, chunk).unwrap();
        }
    }

    // a closed account's computers: each to Trash with the box noting when
    // (one in Trash stays), sent again until the box says it took it; not
    // restored by hand meanwhile; restored with the account, back out;
    // closed again and expired, purged only once the controller saw the
    // close 90 days ago and the box took the delete, and a closed purge the
    // box cannot do sends the delete again
    #[test]
    fn a_closed_accounts_computers_go_to_trash_and_are_purged_after_its_days() {
        use commonty_accounts_worker::closing::CLOSE_SECONDS;
        let mut c = Computers::default();
        let on = cand(4, false, true);
        let (me, other) = ([1u8; 32], [2u8; 32]);
        let (dev, old) = ("0123456789abcdef", "1123456789abcdef");
        c.create(&me, "Alice", &ask(dev, "dev"), &on, 100).unwrap();
        c.create(&me, "Alice", &ask(old, "old"), &on, 100).unwrap();
        c.create(&other, "Bob", &ask("2123456789abcdef", "bobs"), &on, 100).unwrap();
        c.change(&me, old, "delete", 150).unwrap();
        answer_all(&mut c, None);
        let n = c.boxes["4"].waiting.len();
        c.close_owner(&me, 7, 200);
        c.close_owner(&me, 7, 201);
        assert_eq!(sent(&c, n), vec![
            serde_json::json!({ "do": "delete", "id": dev, "closing": true }),
            serde_json::json!({ "do": "delete", "id": old, "closing": true }),
        ], "once while waiting");
        assert!(!c.kept["2123456789abcdef"].closing);
        assert!(c.change(&me, dev, "restore", 202).is_err(), "only restoring the account undoes it");
        // the orders lost on the way: sent again once they lapse
        c.forget(201 + WAIT);
        let n = c.boxes["4"].waiting.len();
        c.close_owner(&me, 7, 201 + WAIT);
        assert_eq!(sent(&c, n).len(), 2);
        answer_all(&mut c, None);
        assert!(c.kept[dev].closing_confirmed && c.kept[old].closing_confirmed);
        // restored: only what the close put in Trash comes back
        let n = c.boxes["4"].waiting.len();
        c.reopen_owner(&me, 300);
        assert_eq!(sent(&c, n), vec![serde_json::json!({ "do": "restore", "id": dev })]);
        assert!(c.kept[old].trashed > 0 && !c.kept[old].closing);
        answer_all(&mut c, None);
        // closed again at 1000 and expired
        c.close_owner(&me, 9, 1000);
        assert_eq!(c.purge_owner(&me, 1000 + CLOSE_SECONDS), 0, "not before the box took the delete");
        answer_all(&mut c, None);
        assert_eq!(c.purge_owner(&me, 1000 + CLOSE_SECONDS - 1), 0, "nor before 90 days of this clock");
        let n = c.boxes["4"].waiting.len();
        assert_eq!(c.purge_owner(&me, 1000 + CLOSE_SECONDS), 2);
        assert_eq!(sent(&c, n), vec![
            serde_json::json!({ "do": "purge", "id": dev, "closed": true }),
            serde_json::json!({ "do": "purge", "id": old, "closed": true }),
        ]);
        assert_eq!(c.purge_owner(&me, 2000 + CLOSE_SECONDS), 0, "once while waiting");
        // signed time not there yet on the box, or no operator answering:
        // the purge alone is asked again, the start the box noted kept
        answer_all(&mut c, Some("signed time is not 90 days past the close yet"));
        assert!(c.kept[dev].closing_confirmed && !c.kept[dev].purging);
        assert_eq!(c.purge_owner(&me, 2000 + CLOSE_SECONDS), 2);
        answer_all(&mut c, Some("no signed time: no operator answers"));
        assert!(c.kept[dev].closing_confirmed && !c.kept[dev].purging);
        let n = c.boxes["4"].waiting.len();
        c.close_owner(&me, 9, 2000 + CLOSE_SECONDS);
        assert_eq!(sent(&c, n).len(), 0, "no closing delete again: it would move the box's start");
        assert_eq!(c.purge_owner(&me, 2000 + CLOSE_SECONDS), 2);
        // the box never noted the close: the delete goes again first
        answer_all(&mut c, Some("this box never heard of the close: it purges nothing"));
        assert!(!c.kept[dev].closing_confirmed);
        let n = c.boxes["4"].waiting.len();
        c.close_owner(&me, 9, 3000 + CLOSE_SECONDS);
        assert_eq!(sent(&c, n).len(), 2);
        assert_eq!(c.purge_owner(&other, u64::MAX), 0, "nobody else's");
    }

    // a ban's terminal purge: every computer to Trash and purged at once,
    // nothing waiting for a close
    #[test]
    fn a_ban_purged_accounts_computers_are_purged_at_once() {
        let mut c = Computers::default();
        let on = cand(4, false, true);
        let (me, other) = ([1u8; 32], [2u8; 32]);
        c.create(&me, "Alice", &ask("0123456789abcdef", "dev"), &on, 100).unwrap();
        c.create(&me, "Alice", &ask("1123456789abcdef", "old"), &on, 100).unwrap();
        c.create(&other, "Bob", &ask("2123456789abcdef", "bobs"), &on, 100).unwrap();
        c.change(&me, "1123456789abcdef", "delete", 150).unwrap();
        answer_all(&mut c, None);
        let n = c.boxes["4"].waiting.len();
        assert_eq!(c.purge_banned(&me, 200), 2);
        assert_eq!(sent(&c, n), vec![
            serde_json::json!({ "do": "delete", "id": "0123456789abcdef" }),
            serde_json::json!({ "do": "purge", "id": "0123456789abcdef" }),
            serde_json::json!({ "do": "purge", "id": "1123456789abcdef" }),
        ]);
        assert_eq!(c.purge_banned(&me, 201), 0, "once while waiting");
        answer_all(&mut c, None);
        assert!(!c.kept.contains_key("0123456789abcdef") && !c.kept.contains_key("1123456789abcdef"));
        assert!(c.kept.contains_key("2123456789abcdef"));
    }

    #[test]
    fn purged_from_trash_once_its_box_freed_it() {
        let signer = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        let fleet = hex::encode([6u8; 32]);
        let mut c = Computers::default();
        let on = cand(4, false, true);
        let me = [1u8; 32];
        let id = "0123456789abcdef";
        c.create(&me, "Alice", &ask(id, "dev"), &on, 100).unwrap();
        assert!(c.change(&me, id, "purge", 200).is_err(), "only from Trash");
        c.change(&me, id, "delete", 200).unwrap();
        c.change(&me, id, "restore", 201).unwrap();
        assert!(c.kept[id].trashed == 0 && !c.kept[id].running, "back, stopped");
        c.change(&me, id, "delete", 202).unwrap();
        assert!(c.change(&[2; 32], id, "purge", 203).is_err(), "not theirs");
        let k = c.change(&me, id, "purge", 203).unwrap();
        assert!(k.purging && k.trashed > 0);
        assert!(c.change(&me, id, "restore", 204).is_err(), "being purged");
        let all = c.answer(4, 0, &fleet, 1, 205, &signer).unwrap();
        let mut last = 0;
        let mut after = 0;
        loop {
            let got = c.answer(4, after, &fleet, 1, 205, &signer).unwrap();
            let Some(o) = got.first() else { break };
            last = o.sequence;
            after = o.sequence;
            let v: serde_json::Value = serde_json::from_str(&o.payload).unwrap();
            let err = (v["do"] == "purge").then(|| "trash: busy".to_string());
            c.outcomes(4, &[Done { seq: o.sequence, error: err, unknown: false }]).unwrap();
        }
        assert!(all.len() == 4 && last > 0);
        // the purge failed: still kept, in Trash, and it may be asked again
        assert!(!c.kept[id].purging && c.kept[id].failed.contains("busy"));
        c.change(&me, id, "purge", 300).unwrap();
        let p = c.answer(4, last, &fleet, 1, 300, &signer).unwrap();
        assert_eq!(p.len(), 1);
        c.outcomes(4, &[Done { seq: p[0].sequence, error: None, unknown: false }]).unwrap();
        assert!(c.kept.is_empty(), "gone once its box freed it");
    }

    // the limit the page shows is what placement would take: a computer of
    // exactly that size is placed, one a quarter core or a MiB more is not
    #[test]
    fn the_room_shown_is_what_placement_takes() {
        let p = Policy { pin_percent: 50, always_on: Res { cpu_millis: 8000, memory: 16 * GIB }, games_elsewhere: 1 };
        let owner = hex::encode([1u8; 32]);
        let mut big = cand(4, false, true);
        big.capabilities = vec!["compute".into(), "compute-cpu:6000".into(), "compute-memory:16384".into()];
        let mut mine = cand(5, true, false);
        mine.capabilities = vec!["compute".into(), "compute-cpu:4000".into(), "compute-memory:8192".into()];
        let boxes = [big.clone(), mine.clone()];
        let mut c = Computers::default();
        let own = Res { cpu_millis: 4000, memory: 8 * GIB };
        c.allowances.insert(owner.clone(), Counted { all: p.always_on, own, ..Default::default() });
        c.create(&[1; 32], "Alice", &Ask { cpu_millis: 2000, memory: 4 * GIB, ..ask("0123456789abcdef", "dev") }, &big, 100).unwrap();
        let fits = |c: &Computers, mine_only: bool| {
            let (r, b) = c.room(&owner, mine_only, "nixos", &boxes, &p).unwrap();
            let place = if mine_only { "myHardwareOnly" } else { "any" };
            let a = Ask { cpu_millis: r.cpu_millis, memory: r.memory, place: place.into(), ..ask("1123456789abcdef", "two") };
            assert_eq!(c.choose(&owner, &a, &boxes, &p).unwrap().id, b.id);
            for more in [Ask { cpu_millis: r.cpu_millis + 250, ..a.clone() }, Ask { memory: r.memory + (1 << 20), ..a.clone() }] {
                assert!(c.choose(&owner, &more, std::slice::from_ref(b), &p).is_err(), "{more:?} on {}", b.name);
            }
            (r, b.id)
        };
        // any box: the fleet box has 4 cores and 12 GiB free less two QEMUs'
        // own, more than the member's own 8 GiB less one
        let (r, id) = fits(&c, false);
        assert_eq!((id, r.cpu_millis, r.memory), (4, 4000, 12 * GIB - 2 * OVERHEAD));
        // my hardware only: half of what their own box has
        let (r, id) = fits(&c, true);
        assert_eq!((id, r.cpu_millis, r.memory), (5, 2000, 4 * GIB));
        // past the allowance elsewhere, only their own box is left
        let tight = Policy { always_on: Res { cpu_millis: 2000, memory: 4 * GIB }, ..p.clone() };
        c.allowances.insert(owner.clone(), Counted { all: tight.always_on, own, ..Default::default() });
        assert_eq!(c.room(&owner, false, "nixos", &boxes, &tight).unwrap().1.id, 5);
        assert!(c.room(&owner, false, "ubuntu", &boxes, &p).is_none(), "no box has that image");
    }

    #[test]
    fn restart_and_a_new_system_disk() {
        let signer = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        let fleet = hex::encode([6u8; 32]);
        let mut c = Computers::default();
        let on = cand(4, false, true);
        let me = [1u8; 32];
        let id = "0123456789abcdef";
        c.create(&me, "Alice", &ask(id, "dev"), &on, 100).unwrap();
        let made = c.answer(4, 0, &fleet, 1, 100, &signer).unwrap();
        let after = made.last().unwrap().sequence;
        assert!(c.change(&me, id, "restart", 200).unwrap().running);
        assert!(c.change(&me, id, "rebuild", 201).is_ok());
        let got: Vec<serde_json::Value> = c.answer(4, after, &fleet, 1, 202, &signer).unwrap().iter().map(|e| serde_json::from_str(&e.payload).unwrap()).collect();
        assert_eq!(got, vec![
            serde_json::json!({ "do": "stop", "id": id }),
            serde_json::json!({ "do": "start", "id": id }),
            serde_json::json!({ "do": "rebuild", "id": id, "wipe": false }),
        ]);
        assert!(c.change(&[2; 32], id, "rebuild", 203).is_err(), "not theirs");
        c.change(&me, id, "delete", 204).unwrap();
        assert!(c.change(&me, id, "restart", 205).is_err(), "in Trash");
        assert!(c.change(&me, id, "rebuild", 205).is_err(), "in Trash");
        assert_eq!((c.kept[id].kind.as_str(), c.kept[id].root_bytes, c.kept[id].home_bytes), (KIND_COMPUTER, 8 * GIB, GIB));
        // one kept before the disks and kind were is a computer
        let old: Kept = serde_json::from_value(serde_json::json!({ "owner": "o", "name": "n", "os": "nixos", "res": { "cpuMillis": 1000, "memory": 1 },
            "mine_only": false, "ours": false, "box_id": 1, "box_key": "k", "running": true })).unwrap();
        assert_eq!((old.kind.as_str(), old.root_bytes), (KIND_COMPUTER, 0));
    }

    #[test]
    fn what_a_member_may_ask() {
        assert!(ask("0123456789abcdef", "dev").check().is_ok());
        for bad in [
            Ask { id: "xyz".into(), ..ask("0", "dev") },
            ask("0123456789abcdef", "Dev Box"),
            ask("0123456789abcdef", "-dev"),
            Ask { os: "windows".into(), ..ask("0123456789abcdef", "dev") },
            Ask { cpu_millis: 300, ..ask("0123456789abcdef", "dev") },
            Ask { user: "Dana".into(), ..ask("0123456789abcdef", "dev") },
            Ask { ssh_keys: vec![], ..ask("0123456789abcdef", "dev") },
            Ask { ssh_keys: vec![format!("{SSH}\nssh-ed25519 AAAA")], ..ask("0123456789abcdef", "dev") },
            Ask { place: "elsewhere".into(), ..ask("0123456789abcdef", "dev") },
            Ask { image: Some("alice/dev".into()), ..ask("0123456789abcdef", "dev") },
            Ask { image: Some("commonty/nixos".into()), os: "ubuntu".into(), ..ask("0123456789abcdef", "dev") },
            Ask { image: None, os: String::new(), ..ask("0123456789abcdef", "dev") },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
        assert_eq!(label("Alice B."), "alice-b");
        let by_id = Ask { image: Some("commonty/nixos".into()), os: String::new(), ..ask("0123456789abcdef", "dev") };
        assert!(by_id.check().is_ok());
        assert_eq!(by_id.os_word(), "nixos");
    }
}
