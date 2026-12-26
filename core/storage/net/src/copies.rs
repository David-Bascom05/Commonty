//! Copies across homes (docs/design/addresses.md, Copies across homes): no
//! controller places anything spread over homes, and Cloudflare never learns
//! which boxes hold copies of the same thing.
//!
//! - Each box signs the room it has for copies now (`Room`, in its reach
//!   record): cores and memory free after its own reserve and its owner's
//!   share, whether it hosts for others, and the fleet services it can run.
//! - Placement is `commonty_storage::homes::place` over the reach book: the
//!   same answer on every box and device, homes first.
//! - A fleet service (public Git, the mail fetchers) is placed by the boxes
//!   themselves: a box runs a copy only where the function names it.
//! - A member's always-on service is placed by one of the member's devices,
//!   which signs the choice (`Placement`) and hands it to each box named,
//!   over the transport or a shared network, never through Cloudflare.
//! - A box that will not run what it is named for signs a `Decline`, which
//!   travels in the book: everyone places around it. Lying can only decline.
use crate::listed::Listed;
use crate::reach::Book;
use crate::wire::{hex, now, Key};
use commonty_storage::homes;
use commonty_storage::keys::{KeySigner, Signers};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

// the most standing declines a box's word counts for: a member's device that
// asks a box for many services cannot fill the book with its declines
pub const MOST_DECLINES: usize = 64;
// the declines of members' services a box signs for one owner in an hour:
// beyond that it still declines, but says nothing more in the book
pub const DECLINES_PER_OWNER: usize = 8;
// the member of a refusal whose copy was no longer here
const UNKNOWN_OWNER: Key = [0; 32];
// the most copies one member pays for on a box that is not theirs: each
// waits on the hourly allowance check
pub const PAID_PER_OWNER: usize = 16;
// a box signs its room every round, and the boxes pull each other's books
// every few minutes while they hold copies: a room older than this is not
// placed on, so a box that is gone is placed around within the hour
pub const ROOM_FRESH: u64 = 60 * 60;
// a decline stands this long, signed again while the box still declines
pub const DECLINE_FOR: u64 = 6 * 60 * 60;
// a box's refusal of a copy whose tokens did not check out stands this long
pub const REFUSED_FOR: u64 = 24 * 60 * 60;
// the most fleet services a room names, and copies a placement names
pub const MOST_FLEET: usize = 8;
pub const MOST_COPIES: usize = 16;
// the file a box's own decisions are written to, for the control agent,
// which starts and stops the fleet services' units (beside the boxes list)
pub const DECISIONS: &str = "fleet-copies.json";
// the member placements a box holds, beside the boxes list
pub const HELD: &str = "copies.json";

fn timely(at: u64, t: u64, most: u64) -> bool {
    at <= t.saturating_add(crate::reach::AHEAD) && t.saturating_sub(at) < most
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

fn key32(v: &Value) -> Option<Key> {
    unhex(v.as_str()?)?.try_into().ok()
}

fn sig64(v: &Value) -> Option<[u8; 64]> {
    unhex(v.as_str()?)?.try_into().ok()
}

fn verify(key: &Key, message: &str, sig: &[u8; 64]) -> bool {
    VerifyingKey::from_bytes(key)
        .and_then(|k| k.verify_strict(message.as_bytes(), &Signature::from_bytes(sig)))
        .is_ok()
}

// a fleet service's name: lowercase letters, digits and hyphens, 1 to 16
pub fn name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 16 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

// What a box has for copies now, as it signed it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    pub cpu_millis: u64,
    pub memory: u64,
    // whether it hosts other members' copies (its owner may opt out)
    pub others: bool,
    // the fleet services it can run, sorted
    pub fleet: Vec<String>,
    pub at: u64,
    pub sig: [u8; 64],
}

pub fn room_message(key: &Key, cpu_millis: u64, memory: u64, others: bool, fleet: &[String], at: u64) -> String {
    format!("commonty storage room v1\n{}\n{at}\n{cpu_millis}\n{memory}\n{}\n{}", hex(key), u8::from(others), fleet.join(","))
}

impl Room {
    pub fn signed(key: &SigningKey, cpu_millis: u64, memory: u64, others: bool, mut fleet: Vec<String>, at: u64) -> Room {
        fleet.retain(|f| name_ok(f));
        fleet.sort();
        fleet.dedup();
        fleet.truncate(MOST_FLEET);
        let me = key.verifying_key().to_bytes();
        let sig = Signer::sign(key, room_message(&me, cpu_millis, memory, others, &fleet, at).as_bytes()).to_bytes();
        Room { cpu_millis, memory, others, fleet, at, sig }
    }

    // as `key` signed it, not from later than `t` allows, not too old
    pub fn valid(&self, key: &Key, t: u64) -> bool {
        self.fleet.len() <= MOST_FLEET
            && self.fleet.iter().all(|f| name_ok(f))
            && self.fleet.windows(2).all(|w| w[0] < w[1])
            && timely(self.at, t, ROOM_FRESH)
            && verify(key, &room_message(key, self.cpu_millis, self.memory, self.others, &self.fleet, self.at), &self.sig)
    }

    pub fn to_json(&self) -> Value {
        json!({ "cpu_millis": self.cpu_millis, "memory": self.memory, "others": self.others,
                "fleet": self.fleet, "at": self.at, "sig": hex(&self.sig) })
    }

    pub fn from_json(v: &Value) -> Option<Room> {
        let fleet: Vec<String> = v["fleet"].as_array()?.iter().take(MOST_FLEET + 1).map(|f| f.as_str().map(String::from)).collect::<Option<_>>()?;
        Some(Room {
            cpu_millis: v["cpu_millis"].as_u64()?,
            memory: v["memory"].as_u64()?,
            others: v["others"].as_bool()?,
            fleet,
            at: v["at"].as_u64()?,
            sig: sig64(&v["sig"])?,
        })
    }
}

// A box's word that it will not run its copy of `service`
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Decline {
    pub box_key: Key,
    pub service: [u8; 32],
    pub at: u64,
    pub sig: [u8; 64],
}

pub fn decline_message(box_key: &Key, service: &[u8; 32], at: u64) -> String {
    format!("commonty copies decline v1\n{}\n{}\n{at}", hex(box_key), hex(service))
}

impl Decline {
    pub fn signed(key: &SigningKey, service: [u8; 32], at: u64) -> Decline {
        let box_key = key.verifying_key().to_bytes();
        let sig = Signer::sign(key, decline_message(&box_key, &service, at).as_bytes()).to_bytes();
        Decline { box_key, service, at, sig }
    }

    // signed by its box, and still standing at `t`
    pub fn current(&self, t: u64) -> bool {
        timely(self.at, t, DECLINE_FOR) && verify(&self.box_key, &decline_message(&self.box_key, &self.service, self.at), &self.sig)
    }

    pub fn to_json(&self) -> Value {
        json!({ "box": hex(&self.box_key), "service": hex(&self.service), "at": self.at, "sig": hex(&self.sig) })
    }

    pub fn from_json(v: &Value) -> Option<Decline> {
        Some(Decline { box_key: key32(&v["box"])?, service: key32(&v["service"])?, at: v["at"].as_u64()?, sig: sig64(&v["sig"])? })
    }
}

// The newest standing decline of each box for each service. A box's
// declines of members' services count for its newest MOST_DECLINES only;
// its declines of fleet services (`fleet`: their ids) have their own room,
// so members' placements cannot push them out.
pub fn newest_declines(all: impl IntoIterator<Item = Decline>, t: u64, fleet: &BTreeSet<[u8; 32]>) -> Vec<Decline> {
    let mut by: BTreeMap<(Key, [u8; 32]), Decline> = BTreeMap::new();
    for d in all.into_iter().filter(|d| d.current(t)) {
        if by.get(&(d.box_key, d.service)).is_none_or(|o| d.at > o.at) {
            by.insert((d.box_key, d.service), d);
        }
    }
    let mut out: Vec<Decline> = by.into_values().collect();
    out.sort_by_key(|d| std::cmp::Reverse(d.at));
    let mut per: BTreeMap<Key, usize> = BTreeMap::new();
    out.retain(|d| {
        if fleet.contains(&d.service) {
            return true;
        }
        let n = per.entry(d.box_key).or_insert(0);
        *n += 1;
        *n <= MOST_DECLINES
    });
    out.truncate(crate::reach::MOST_STATEMENTS);
    out.sort();
    out
}

pub fn declined(book: &Book, k: &Key, service: &[u8; 32], t: u64) -> bool {
    book.declines.iter().any(|d| &d.box_key == k && &d.service == service && d.current(t))
}

// a member's copy of one service, as boxes keep it and decline it: the
// member's key and the service's id together, so one member's id is never
// another's, and a member cannot take over another's by naming its id
pub fn copy_id(owner: &Key, service: &[u8; 32]) -> [u8; 32] {
    let mut h = blake3::Hasher::new_derive_key("commonty copies copy v1");
    h.update(owner);
    h.update(service);
    *h.finalize().as_bytes()
}

// a fleet service's id: the same on every box
pub fn fleet_service(name: &str) -> [u8; 32] {
    blake3::derive_key("commonty copies fleet service v1", name.as_bytes())
}

fn room_of<'a>(book: &'a Book, k: &Key, t: u64) -> Option<&'a Room> {
    book.records.get(k).and_then(|r| r.room.as_ref()).filter(|r| timely(r.at, t, ROOM_FRESH))
}

// Where a fleet service's `want` copies run, as every box works it out from
// the book: boxes that say they can run it and have not declined it, homes
// first. The boxes of the signed list are the trusted observers.
pub fn fleet_copies(name: &str, want: usize, book: &Book, listed: &[Key], t: u64) -> Vec<Key> {
    let id = fleet_service(name);
    let homes = book.homes_of(listed, listed, t);
    let fits = |k: &Key| room_of(book, k, t).is_some_and(|r| r.fleet.iter().any(|f| f == name)) && !declined(book, k, &id, t);
    homes::place(&id, want, &homes, &fits)
}

// What a member asks for one always-on service
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub service: [u8; 32],
    pub want: usize,
    pub cpu_millis: u64,
    pub memory: u64,
    // My hardware only: the member's own boxes alone
    pub mine_only: bool,
}

// Where a member's device places a service: among `boxes`, homes first, by
// what each box's room says; the member's own boxes (`mine`) always host it,
// others' only when they host for others. A box that holds a copy now keeps
// it while it is still named (`held`); a new one needs the room for it.
// `trusted`: the observers this device takes homes from (its owner's boxes).
#[allow(clippy::too_many_arguments)]
pub fn member_copies(owner: &Key, ask: &Ask, book: &Book, boxes: &[Key], trusted: &[Key], mine: &BTreeSet<Key>, held: &[Key], t: u64) -> Vec<Key> {
    let copy = copy_id(owner, &ask.service);
    let homes = book.homes_of(boxes, trusted, t);
    let fits = |k: &Key| {
        let Some(r) = room_of(book, k, t) else { return false };
        (!ask.mine_only || mine.contains(k))
            && (mine.contains(k) || r.others)
            && (held.contains(k) || (r.cpu_millis >= ask.cpu_millis && r.memory >= ask.memory))
            && !declined(book, k, &copy, t)
    };
    homes::place(&copy, ask.want.min(MOST_COPIES), &homes, &fits)
}

// A member's placement of one service, signed by one of its devices
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub service: [u8; 32],
    pub owner: Key,
    // a newer placement of the same service replaces an older one
    pub gen: u64,
    pub at: u64,
    pub want: u32,
    pub cpu_millis: u64,
    pub memory: u64,
    pub mine_only: bool,
    pub boxes: Vec<Key>,
    pub signer: Key,
    pub sig: [u8; 64],
}

#[allow(clippy::too_many_arguments)]
pub fn placement_message(service: &[u8; 32], owner: &Key, gen: u64, at: u64, want: u32, cpu_millis: u64, memory: u64, mine_only: bool, boxes: &[Key]) -> String {
    let boxes: Vec<String> = boxes.iter().map(|b| hex(b)).collect();
    format!(
        "commonty copies place v1\n{}\n{}\n{gen}\n{at}\n{want}\n{cpu_millis}\n{memory}\n{}\n{}",
        hex(service),
        hex(owner),
        u8::from(mine_only),
        boxes.join(",")
    )
}

impl Placement {
    pub fn signed(key: &dyn KeySigner, owner: Key, ask: &Ask, gen: u64, boxes: Vec<Key>, at: u64) -> Placement {
        let want = ask.want.min(MOST_COPIES) as u32;
        let msg = placement_message(&ask.service, &owner, gen, at, want, ask.cpu_millis, ask.memory, ask.mine_only, &boxes);
        Placement {
            service: ask.service,
            owner,
            gen,
            at,
            want,
            cpu_millis: ask.cpu_millis,
            memory: ask.memory,
            mine_only: ask.mine_only,
            boxes,
            signer: key.public(),
            sig: key.sign(msg.as_bytes()),
        }
    }

    // its signature, and its shape: no box twice, at most MOST_COPIES
    pub fn sig_ok(&self) -> bool {
        let set: BTreeSet<&Key> = self.boxes.iter().collect();
        set.len() == self.boxes.len()
            && self.boxes.len() <= MOST_COPIES
            && self.want as usize <= MOST_COPIES
            && verify(
                &self.signer,
                &placement_message(&self.service, &self.owner, self.gen, self.at, self.want, self.cpu_millis, self.memory, self.mine_only, &self.boxes),
                &self.sig,
            )
    }

    // the copy boxes keep it as (copy_id)
    pub fn copy(&self) -> [u8; 32] {
        copy_id(&self.owner, &self.service)
    }

    pub fn ask(&self) -> Ask {
        Ask { service: self.service, want: self.want as usize, cpu_millis: self.cpu_millis, memory: self.memory, mine_only: self.mine_only }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "service": hex(&self.service), "owner": hex(&self.owner), "gen": self.gen, "at": self.at,
            "want": self.want, "cpu_millis": self.cpu_millis, "memory": self.memory, "mine_only": self.mine_only,
            "boxes": self.boxes.iter().map(|b| hex(b)).collect::<Vec<_>>(),
            "signer": hex(&self.signer), "sig": hex(&self.sig),
        })
    }

    pub fn from_json(v: &Value) -> Option<Placement> {
        let boxes: Vec<Key> = v["boxes"].as_array()?.iter().take(MOST_COPIES + 1).map(key32).collect::<Option<_>>()?;
        Some(Placement {
            service: key32(&v["service"])?,
            owner: key32(&v["owner"])?,
            gen: v["gen"].as_u64()?,
            at: v["at"].as_u64()?,
            want: u32::try_from(v["want"].as_u64()?).ok()?,
            cpu_millis: v["cpu_millis"].as_u64()?,
            memory: v["memory"].as_u64()?,
            mine_only: v["mine_only"].as_bool()?,
            boxes,
            signer: key32(&v["signer"])?,
            sig: sig64(&v["sig"])?,
        })
    }
}

// What a box answers a placement
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    // it runs its copy
    Runs,
    // it runs it once given this many allowance tokens (not the member's
    // box), made under this month's key as the box read it: the device
    // refuses a key from the users Worker that is not this one, so the
    // Worker cannot give one account a key of its own
    Tokens(u32, Option<[u8; 32]>),
    // it will not, and has said so in the book
    Declined(String),
}

impl Answer {
    pub fn to_json(&self) -> Value {
        match self {
            Answer::Runs => json!({ "runs": true }),
            Answer::Tokens(n, key) => json!({ "tokens": n, "key": key.map(|k| hex(&k)) }),
            Answer::Declined(why) => json!({ "declined": why }),
        }
    }

    pub fn from_json(v: &Value) -> Option<Answer> {
        if v["runs"] == json!(true) {
            return Some(Answer::Runs);
        }
        if let Some(n) = v["tokens"].as_u64() {
            return Some(Answer::Tokens(u32::try_from(n).ok()?, key32(&v["key"])));
        }
        v["declined"].as_str().map(|w| Answer::Declined(w.to_string()))
    }
}

// How a box takes allowance tokens for a copy on behalf of someone else
// (allowance.rs): `take` checks their shape and holds them for the hourly
// check; `refused` hands back the copies whose tokens did not check out
pub trait Payment: Send + Sync {
    fn units(&self, cpu_millis: u64, memory: u64) -> u32;
    fn take(&self, copy: [u8; 32], tokens: Vec<String>, units: u32) -> Result<(), String>;
    fn refused(&self) -> Vec<[u8; 32]>;
    // this month's key, as this box read it, for the device's tokens
    fn key(&self) -> Option<[u8; 32]>;
    // entries from before copies were keyed by member (raw service ids),
    // until `migrated` says the migration is done (Copies::migrate_payment)
    fn legacy_ids(&self) -> Vec<[u8; 32]> {
        Vec::new()
    }
    fn migrated(&self, _renames: &[([u8; 32], [u8; 32])]) {}
}

impl Payment for crate::allowance::Allowance {
    fn units(&self, cpu_millis: u64, memory: u64) -> u32 {
        crate::allowance::units(cpu_millis, memory)
    }
    fn take(&self, copy: [u8; 32], tokens: Vec<String>, units: u32) -> Result<(), String> {
        crate::allowance::Allowance::take(self, copy, tokens, units)
    }
    fn refused(&self) -> Vec<[u8; 32]> {
        self.refused_copies()
    }
    fn key(&self) -> Option<[u8; 32]> {
        self.month_key(commonty_accounts_worker::allowance::month_of(now()))
    }
    fn legacy_ids(&self) -> Vec<[u8; 32]> {
        crate::allowance::Allowance::legacy_ids(self)
    }
    fn migrated(&self, renames: &[([u8; 32], [u8; 32])]) {
        crate::allowance::Allowance::migrated(self, renames)
    }
}

// One fleet service a box can run, and the copies the fleet wants of it
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize, PartialEq, Eq)]
pub struct FleetService {
    pub name: String,
    #[serde(default = "two")]
    pub want: usize,
    #[serde(default)]
    pub cpu_millis: u64,
    #[serde(default)]
    pub memory: u64,
    // where it answers on this box, for the front door (front.rs)
    #[serde(default)]
    pub local: Option<String>,
}

fn two() -> usize {
    2
}

// A host the front door answers for, and the fleet service behind it; a
// host "*" stands for any not named
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize, PartialEq, Eq)]
pub struct Site {
    pub hosts: Vec<String>,
    pub service: String,
}

// The domain members' sites are under, where the box's program for them
// answers, and the file it writes which boxes hold which site to (front.rs,
// `Door`)
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize, PartialEq, Eq)]
pub struct MemberSites {
    pub domain: String,
    pub local: String,
    pub doors: PathBuf,
    // where the sites' tunnel comes in (front.rs, `listen_sites`)
    #[serde(default)]
    pub front: Option<String>,
    // the domain is Commonty's own, so what is no site's name in it is one of
    // Commonty's services (sites.md, Under commonty.org for now)
    #[serde(default)]
    pub owner_only: bool,
    // with it, the owner's boxes that hold sites, keys in hex: no visitor is
    // sent to any other, whatever a placement says
    #[serde(default)]
    pub boxes: BTreeSet<String>,
}

impl MemberSites {
    pub fn may_hold(&self, k: &Key) -> bool {
        !self.owner_only || self.boxes.contains(&hex(k))
    }
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize, PartialEq, Eq)]
pub struct CopiesConfig {
    #[serde(default)]
    pub fleet: Vec<FleetService>,
    // whether this box hosts other members' copies
    #[serde(default = "yes")]
    pub others: bool,
    // kept for the box itself, never offered
    #[serde(default = "reserve_cpu")]
    pub reserve_cpu_millis: u64,
    #[serde(default = "reserve_memory")]
    pub reserve_memory: u64,
    // the most of the box its owner's own copies take (the 60% rule)
    #[serde(default = "sixty")]
    pub pin_percent: u64,
    // tests: the room said, instead of what /proc says
    #[serde(default)]
    pub room: Option<(u64, u64)>,
    // the front door: where it listens on this box (the tunnel's origin)
    #[serde(default)]
    pub front: Option<String>,
    #[serde(default)]
    pub sites: Vec<Site>,
    // members' sites (docs/design/sites.md), when this box serves them
    #[serde(default)]
    pub member_sites: Option<MemberSites>,
    // seconds between rounds
    #[serde(default = "every")]
    pub every: u64,
}

fn yes() -> bool {
    true
}
fn reserve_cpu() -> u64 {
    1000
}
fn reserve_memory() -> u64 {
    2 << 30
}
fn sixty() -> u64 {
    60
}
fn every() -> u64 {
    30
}

impl Default for CopiesConfig {
    fn default() -> CopiesConfig {
        serde_json::from_value(json!({})).unwrap_or_else(|_| unreachable!())
    }
}

// A box's part: its room, its fleet services, the member copies it holds
pub struct Copies {
    pub me: Key,
    key: Arc<SigningKey>,
    pub listed: Arc<Listed>,
    pub cfg: CopiesConfig,
    // the owners whose box this is (its sealed settings): their copies need
    // no tokens, and only theirs are My hardware only
    owners: Vec<Key>,
    held: Mutex<BTreeMap<[u8; 32], Placement>>,
    // the allowance units already paid for each member copy held here
    paid: Mutex<BTreeMap<[u8; 32], u32>>,
    held_at: Option<PathBuf>,
    decisions_at: Option<PathBuf>,
    // the fleet services this box runs now
    running: Mutex<BTreeSet<String>>,
    pub payment: std::sync::OnceLock<Arc<dyn Payment>>,
    // the book declines signed lately for each owner's placements
    signed_for: Mutex<BTreeMap<Key, Vec<u64>>>,
    // this box's own refusals (tokens that did not check out): whose, since
    // when, and when last signed; signed again, within the owner's budget,
    // only when the last decline is about to run out
    refusals: Mutex<BTreeMap<[u8; 32], (Key, u64, u64)>>,
    pub doors: crate::front::Doors,
}

fn meminfo_available() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

fn meminfo_total() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

impl Copies {
    // `state`: the directory the boxes list is kept in, None in tests
    pub fn new(key: Arc<SigningKey>, listed: Arc<Listed>, cfg: CopiesConfig, owners: Vec<Key>, state: Option<PathBuf>) -> Arc<Copies> {
        let held_at = state.as_ref().map(|d| d.join(HELD));
        let kept: Vec<(Placement, u32)> = held_at
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map(|v| {
                v.as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| Some((Placement::from_json(e)?, u32::try_from(e["paid"].as_u64().unwrap_or(0)).unwrap_or(0))))
                    .filter(|(p, _)| p.sig_ok())
                    .collect()
            })
            .unwrap_or_default();
        let paid = kept.iter().map(|(p, n)| (p.copy(), *n)).collect();
        let held = kept.into_iter().map(|(p, _)| (p.copy(), p)).collect();
        Arc::new(Copies {
            me: key.verifying_key().to_bytes(),
            key,
            listed,
            cfg,
            owners,
            held: Mutex::new(held),
            paid: Mutex::new(paid),
            held_at,
            decisions_at: state.map(|d| d.join(DECISIONS)),
            running: Mutex::new(BTreeSet::new()),
            payment: std::sync::OnceLock::new(),
            signed_for: Mutex::default(),
            refusals: Mutex::default(),
            doors: crate::front::Doors::default(),
        })
    }

    fn held(&self) -> std::sync::MutexGuard<'_, BTreeMap<[u8; 32], Placement>> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn paid_for(&self, service: &[u8; 32]) -> u32 {
        self.paid.lock().unwrap_or_else(|e| e.into_inner()).get(service).copied().unwrap_or(0)
    }

    // a copy let go: its placement and what was paid for it
    fn drop_copy(&self, service: &[u8; 32]) {
        self.held().remove(service);
        self.paid.lock().unwrap_or_else(|e| e.into_inner()).remove(service);
    }

    fn keep_held(&self) {
        let Some(path) = &self.held_at else { return };
        let paid = self.paid.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let all: Vec<Value> = self
            .held()
            .values()
            .map(|p| {
                let mut v = p.to_json();
                v["paid"] = json!(paid.get(&p.copy()).copied().unwrap_or(0));
                v
            })
            .collect();
        let tmp = path.with_extension("tmp");
        if let Err(e) = std::fs::write(&tmp, serde_json::to_vec(&all).unwrap_or_default()).and_then(|_| std::fs::rename(&tmp, path)) {
            eprintln!("copies: not kept: {e}");
        }
    }

    // what the copies here take: member copies and the fleet services running
    fn taken(&self) -> (u64, u64) {
        let held = self.held();
        let running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let fleet = self.cfg.fleet.iter().filter(|f| running.contains(&f.name));
        let cpu = held.values().map(|p| p.cpu_millis).chain(fleet.clone().map(|f| f.cpu_millis)).sum();
        let mem = held.values().map(|p| p.memory).chain(fleet.map(|f| f.memory)).sum();
        (cpu, mem)
    }

    // the cores and memory free for a new copy now: what the box has, less
    // its reserve and what its copies take (memory as the kernel says)
    pub fn room_now(&self) -> (u64, u64) {
        if let Some(r) = self.cfg.room {
            let (cpu, mem) = self.taken();
            return (r.0.saturating_sub(cpu), r.1.saturating_sub(mem));
        }
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
        let (cpu, _) = self.taken();
        let cpu_free = (cores * 1000).saturating_sub(self.cfg.reserve_cpu_millis).saturating_sub(cpu);
        let mem_free = meminfo_available().unwrap_or(0).saturating_sub(self.cfg.reserve_memory);
        (cpu_free, mem_free)
    }

    fn capacity(&self) -> (u64, u64) {
        match self.cfg.room {
            Some(r) => r,
            None => (
                std::thread::available_parallelism().map_or(1, |n| n.get() as u64) * 1000,
                meminfo_total().unwrap_or(0),
            ),
        }
    }

    // this box's room, signed now, into its own record
    pub fn sign_room(&self, t: u64) -> Room {
        let (cpu, mem) = self.room_now();
        let fleet = self.cfg.fleet.iter().map(|f| f.name.clone()).collect();
        let room = Room::signed(&self.key, cpu, mem, self.cfg.others, fleet, t);
        self.listed.take_own_room(self.me, room.clone());
        room
    }

    fn decline(&self, service: [u8; 32], why: &str) {
        eprintln!("copies: declined {}: {why}", &hex(&service)[..16]);
        self.listed.take_declines(vec![Decline::signed(&self.key, service, now())]);
    }

    // a member's placement declined: in the book at most DECLINES_PER_OWNER
    // times an hour for one owner, so one member cannot fill it
    fn decline_for(&self, owner: &Key, service: [u8; 32], why: &str) -> bool {
        let t = now();
        let mut by = self.signed_for.lock().unwrap_or_else(|e| e.into_inner());
        by.retain(|_, at| {
            at.retain(|x| t.saturating_sub(*x) < 3600);
            !at.is_empty()
        });
        let at = by.entry(*owner).or_default();
        if at.len() >= DECLINES_PER_OWNER {
            eprintln!("copies: declined {} (not said again this hour): {why}", &hex(&service)[..16]);
            return false;
        }
        at.push(t);
        drop(by);
        self.decline(service, why);
        true
    }

    fn book(&self) -> Book {
        self.listed.book()
    }

    // the boxes the list names, and this one
    fn keys(&self) -> Vec<Key> {
        let mut k: Vec<Key> = self.listed.boxes().into_iter().map(|b| b.key).collect();
        if !k.contains(&self.me) {
            k.push(self.me);
        }
        k
    }

    // where each of this box's fleet services runs, as the book says now
    pub fn fleet_now(&self, t: u64) -> Vec<(FleetService, Vec<Key>)> {
        let (book, keys) = (self.book(), self.keys());
        self.cfg.fleet.iter().map(|f| (f.clone(), fleet_copies(&f.name, f.want, &book, &keys, t))).collect()
    }

    // the copies of a service, by its name for a fleet service or its id
    pub fn holders(&self, service: &str) -> Vec<Key> {
        if let Some(f) = self.cfg.fleet.iter().find(|f| f.name == service) {
            return fleet_copies(&f.name, f.want, &self.book(), &self.keys(), now());
        }
        let id: Option<[u8; 32]> = unhex(service).and_then(|b| b.try_into().ok());
        id.and_then(|id| self.held().get(&id).map(|p| p.boxes.clone())).unwrap_or_default()
    }

    pub fn runs(&self, name: &str) -> bool {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).contains(name)
    }

    // the services this box holds a copy of: each fleet service it runs by
    // name, each member's by its id, with every copy of it
    pub fn mine(&self) -> Vec<(String, Vec<Key>)> {
        let t = now();
        let mut out: Vec<(String, Vec<Key>)> = self
            .fleet_now(t)
            .into_iter()
            .filter(|(f, _)| self.runs(&f.name))
            .map(|(f, at)| (f.name, at))
            .collect();
        out.extend(self.held().values().map(|p| (hex(&p.copy()), p.boxes.clone())));
        out
    }

    // One round: the room signed again, each fleet service run where the
    // book names this box (else declined), member copies whose tokens came
    // back refused dropped. What runs is written for the control agent.
    pub fn round(&self) -> Vec<String> {
        let t = now();
        self.sign_room(t);
        if let Some(sites) = &self.cfg.member_sites {
            let seen = crate::doubts::read(&sites.doors);
            if !seen.is_empty() {
                self.listed.take_doubts(seen.into_iter().map(|s| crate::doubts::Doubt::signed(&self.key, s)).collect());
            }
        }
        if let Some(p) = self.payment.get() {
            let refused = p.refused();
            if !refused.is_empty() {
                let owners: Vec<([u8; 32], Option<Key>)> = refused.iter().map(|id| (*id, self.held().get(id).map(|p| p.owner))).collect();
                for (id, _) in &owners {
                    self.drop_copy(id);
                }
                // every refusal stands, whether its copy is still here or not
                // (a copy id names its member: a placement of it is refused
                // again); one whose member is not known counts for no member
                {
                    let mut r = self.refusals.lock().unwrap_or_else(|e| e.into_inner());
                    for (id, owner) in owners {
                        r.insert(id, (owner.unwrap_or(UNKNOWN_OWNER), t, 0));
                    }
                }
                self.keep_held();
            }
        }
        // this box's own refusals: signed when new and again only as the last
        // decline nears its end, each within its owner's budget; a refusal
        // stands for a day
        let due: Vec<([u8; 32], Key)> = {
            let mut r = self.refusals.lock().unwrap_or_else(|e| e.into_inner());
            r.retain(|_, (_, since, _)| t.saturating_sub(*since) < REFUSED_FOR);
            r.iter()
                .filter(|(_, (_, _, last))| t.saturating_sub(*last) >= DECLINE_FOR - DECLINE_FOR / 6)
                .map(|(id, (owner, _, _))| (*id, *owner))
                .collect()
        };
        for (id, owner) in due {
            if self.decline_for(&owner, id, "its allowance tokens did not check out") {
                if let Some(e) = self.refusals.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&id) {
                    e.2 = t;
                }
            }
        }
        let placed = self.fleet_now(t);
        let mut now_running = BTreeSet::new();
        for (f, at) in &placed {
            if !at.contains(&self.me) {
                continue;
            }
            let was = self.runs(&f.name);
            let (cpu, mem) = self.room_now();
            if was || (cpu >= f.cpu_millis && mem >= f.memory) {
                now_running.insert(f.name.clone());
            } else {
                self.decline(fleet_service(&f.name), "no room for it");
            }
        }
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = now_running.clone();
        let run: Vec<String> = now_running.into_iter().collect();
        if let Some(path) = &self.decisions_at {
            let text = serde_json::to_vec(&json!({ "run": run, "at": t })).unwrap_or_default();
            let tmp = path.with_extension("tmp");
            if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)) {
                eprintln!("copies: decisions not written: {e}");
            }
        }
        run
    }

    // Once, when payment is set up, and recorded by the payment as done:
    // entries from before copies were keyed by member name the raw service
    // id. Before then a box held one copy a raw id, so the copy that has it
    // now is that entry's (its owner the token's): the entry moves to its
    // copy id, and a refusal then drops that copy alone. An id that is a
    // held copy's own id stays as it is. With no copy holding it there is
    // nothing left to drop. Should two members' copies share it (which the
    // old keying could not make), it is not guessed: each of those members
    // is refused new paid copies here for the day (fail closed), and no
    // copy is touched.
    pub fn migrate_payment(&self) {
        let Some(pay) = self.payment.get() else { return };
        let ids = pay.legacy_ids();
        let mut renames = Vec::new();
        let t = now();
        for id in ids {
            let held = self.held();
            if held.contains_key(&id) {
                continue;
            }
            let found: Vec<(Key, [u8; 32])> = held.values().filter(|p| p.service == id).map(|p| (p.owner, p.copy())).collect();
            drop(held);
            match found.as_slice() {
                [] => {}
                [(_, copy)] => renames.push((id, *copy)),
                many => {
                    let mut r = self.refusals.lock().unwrap_or_else(|e| e.into_inner());
                    for (owner, _) in many {
                        r.insert(copy_id(owner, &id), (*owner, t, t));
                    }
                }
            }
        }
        pay.migrated(&renames);
        self.keep_held();
    }

    // whether this is the owner's own box
    pub fn own(&self, owner: &Key) -> bool {
        self.owners.contains(owner)
    }

    // A member's device places a service here (server.rs, Op::Place): the
    // placement signed by a device `signers` accepts and naming this box.
    // Runs it, asks for tokens, or declines (said in the book).
    pub fn take(&self, placement: Placement, tokens: Vec<String>, signers: &Signers) -> Answer {
        if !placement.sig_ok() || !signers.accepts(&placement.signer) || placement.owner != signers.owner {
            return Answer::Declined("not a placement the owner's device signed".into());
        }
        if !placement.boxes.contains(&self.me) {
            // a newer placement that leaves this box out: its copy goes
            let older = self.held().get(&placement.copy()).is_some_and(|h| h.owner == placement.owner && h.gen < placement.gen);
            if older {
                self.drop_copy(&placement.copy());
                self.keep_held();
                return Answer::Declined("no longer named: let go".into());
            }
            return Answer::Declined("this box is not named".into());
        }
        if placement.at > now().saturating_add(crate::reach::AHEAD) {
            return Answer::Declined("dated ahead".into());
        }
        let held = self.held().get(&placement.copy()).cloned();
        if let Some(h) = &held {
            if h.owner != placement.owner {
                return Answer::Declined("another member's service".into());
            }
            if placement.gen < h.gen {
                return Answer::Declined("an older placement".into());
            }
            if placement.gen == h.gen && placement == *h {
                return Answer::Runs;
            }
        }
        let own = self.own(&placement.owner);
        let refuse = |why: &str| {
            self.decline_for(&placement.owner, placement.copy(), why);
            Answer::Declined(why.into())
        };
        // a copy whose tokens did not check out is not taken back; and while
        // one of a member's refusals stands, no new copy of theirs is paid
        // for here (checked below, for others' boxes)
        let (this_refused, owner_refused) = {
            let r = self.refusals.lock().unwrap_or_else(|e| e.into_inner());
            (r.contains_key(&placement.copy()), r.values().any(|(o, _, _)| *o == placement.owner))
        };
        if this_refused {
            return Answer::Declined("its allowance tokens did not check out".into());
        }
        if placement.mine_only && !own {
            return refuse("My hardware only, and this is not the member's box");
        }
        if !own && !self.cfg.others {
            return refuse("this box does not host for others");
        }
        let grow = held.as_ref().map_or((placement.cpu_millis, placement.memory), |h| {
            (placement.cpu_millis.saturating_sub(h.cpu_millis), placement.memory.saturating_sub(h.memory))
        });
        let (cpu, mem) = self.room_now();
        if cpu < grow.0 || mem < grow.1 {
            return refuse("no room for it");
        }
        if own && placement.mine_only {
            // the 60% rule: the owner's own copies take at most that share
            let (cap_cpu, cap_mem) = self.capacity();
            let pinned = self.held().values().filter(|p| p.mine_only && p.owner == placement.owner && p.copy() != placement.copy()).fold((0u64, 0u64), |a, p| (a.0 + p.cpu_millis, a.1 + p.memory));
            let pct = self.cfg.pin_percent.min(100);
            if pinned.0 + placement.cpu_millis > cap_cpu * pct / 100 || pinned.1 + placement.memory > cap_mem / 100 * pct {
                return refuse("past the owner's share of this box");
            }
        }
        if !own {
            let Some(pay) = self.payment.get() else {
                return refuse("this box takes no allowance tokens");
            };
            if held.is_none() && owner_refused {
                return Answer::Declined("this member's tokens did not check out here lately".into());
            }
            let paying = self.held().values().filter(|p| p.owner == placement.owner && p.copy() != placement.copy()).count();
            if held.is_none() && paying >= PAID_PER_OWNER {
                return refuse("this member has as many copies here as a box takes");
            }
            // what is paid for already counts until the month turns; only
            // the units this placement needs beyond it are asked for
            let units = pay.units(placement.cpu_millis, placement.memory);
            let before = if held.is_some() { self.paid_for(&placement.copy()) } else { 0 };
            let extra = units.saturating_sub(before);
            if extra > 0 {
                if tokens.is_empty() {
                    return Answer::Tokens(extra, pay.key());
                }
                if let Err(e) = pay.take(placement.copy(), tokens, extra) {
                    return Answer::Declined(format!("tokens: {e}"));
                }
                self.paid.lock().unwrap_or_else(|e| e.into_inner()).insert(placement.copy(), before + extra);
            }
        }
        self.held().insert(placement.copy(), placement);
        self.keep_held();
        Answer::Runs
    }

    // a member's placement this box holds, by its copy id (copy_id)
    pub fn placement(&self, copy: &[u8; 32]) -> Option<Placement> {
        self.held().get(copy).cloned()
    }

    // a newer placement of a held service from another copy (replica.rs):
    // taken when the owner's device signed it and it asks no more of this
    // box (no more cores or memory, the same choice): anything more is the
    // device's to hand this box itself (`take`: room, the choice, payment).
    // This box gone from it drops its copy.
    pub fn newer(&self, p: Placement, signers: &Signers) {
        if !p.sig_ok() || !signers.accepts(&p.signer) || p.owner != signers.owner {
            return;
        }
        let Some(h) = self.held().get(&p.copy()).cloned() else { return };
        if h.owner != p.owner || p.gen <= h.gen {
            return;
        }
        if !p.boxes.contains(&self.me) {
            self.drop_copy(&p.copy());
        } else if p.cpu_millis <= h.cpu_millis && p.memory <= h.memory && p.mine_only == h.mine_only {
            self.held().insert(p.copy(), p);
        } else {
            return;
        }
        self.keep_held();
    }

    // what this box says of its copies: where each is, and whether a service
    // that should run more than once runs in fewer than two homes ("reduced
    // redundancy: every copy in one home", the boxes' and the app's to say)
    pub fn status(&self) -> Value {
        let t = now();
        let homes = self.book().homes_of(&self.keys(), &self.keys(), t);
        let reduced = |want: usize, at: &[Key]| {
            if want >= 2 && at.len() < want {
                Some(format!("reduced redundancy: {} of {want} copies", at.len()))
            } else if want >= 2 && homes::homes_used(at, &homes) < 2 {
                Some("reduced redundancy: every copy in one home".to_string())
            } else {
                None
            }
        };
        let fleet: Vec<Value> = self
            .fleet_now(t)
            .into_iter()
            .map(|(f, at)| json!({ "name": f.name, "copies": at.iter().map(|k| hex(k)).collect::<Vec<_>>(), "runs": self.runs(&f.name), "reduced": reduced(f.want, &at) }))
            .collect();
        let member: Vec<Value> = self.held().values().map(|p| json!({ "service": hex(&p.copy()), "gen": p.gen, "copies": p.boxes.iter().map(|k| hex(k)).collect::<Vec<_>>(), "reduced": reduced(p.want as usize, &p.boxes) })).collect();
        json!({ "fleet": fleet, "member": member })
    }
}

// A box as a member's device reaches it, and the ways to it
pub struct Reached {
    pub key: Key,
    pub routes: Vec<crate::remote::Route>,
}

// What a member's device does with one always-on service: places it from the
// book (`member_copies`), signs the choice, and hands it to each box named,
// over the transport or a shared network and never through the Cloudflare
// relay, paying with allowance tokens a box that asks (`tokens(n)`); a box
// that declines or does not answer is placed around, up to three times.
// The boxes that held it before and are left out are told, so they let go.
// The placement every named box took.
#[allow(clippy::too_many_arguments)]
pub fn place_member(
    signer: Arc<dyn KeySigner>,
    owner: Key,
    ask: &Ask,
    gen: u64,
    book: &Book,
    boxes: &[Reached],
    trusted: &[Key],
    mine: &BTreeSet<Key>,
    held: &[Key],
    link: Option<Arc<crate::link::Link>>,
    tokens: &mut dyn FnMut(u32, Option<[u8; 32]>) -> Vec<String>,
) -> Result<Placement, String> {
    use crate::remote::{RemoteStore, Route};
    use crate::wire::{Op, Status};
    let mut book = book.clone();
    let keys: Vec<Key> = boxes.iter().map(|b| b.key).collect();
    let name = format!("o/{}/copies", hex(&owner));
    let send = |k: &Key, p: &Placement, t: Vec<String>| -> Result<Answer, String> {
        let routes: Vec<Route> = boxes
            .iter()
            .find(|b| &b.key == k)
            .map(|b| b.routes.iter().filter(|r| !matches!(r, Route::Relay(_))).cloned().collect())
            .unwrap_or_default();
        if routes.is_empty() && link.is_none() {
            return Err("no way to it but the Cloudflare relay".into());
        }
        let mut store = RemoteStore::new(*k, signer.clone(), routes);
        if let Some(l) = &link {
            store = store.with_link(l.clone());
        }
        let body = serde_json::to_vec(&json!({ "placement": p.to_json(), "tokens": t })).unwrap_or_default();
        let a = store.call(Op::Place, &name, 0, 0, body).map_err(|e| e.to_string())?;
        if a.status != Status::Ok {
            return Err(format!("{:?}: {}", a.status, String::from_utf8_lossy(&a.body)));
        }
        serde_json::from_slice::<Value>(&a.body).ok().and_then(|v| Answer::from_json(&v)).ok_or_else(|| "an answer that does not read".into())
    };
    let mut why = String::from("no box has room for it");
    for round in 0..4u64 {
        let at = member_copies(&owner, ask, &book, &keys, trusted, mine, held, now());
        if at.is_empty() {
            return Err(why);
        }
        let p = Placement::signed(signer.as_ref(), owner, ask, gen + round, at.clone(), now());
        let mut out = Vec::new();
        for k in &at {
            let mut a = send(k, &p, Vec::new());
            if let Ok(Answer::Tokens(n, key)) = a {
                a = send(k, &p, tokens(n, key));
            }
            match a {
                Ok(Answer::Runs) => {}
                Ok(other) => {
                    why = format!("{}: {other:?}", &hex(k)[..8]);
                    out.push(*k);
                }
                Err(e) => {
                    why = format!("{}: {e}", &hex(k)[..8]);
                    out.push(*k);
                }
            }
        }
        if out.is_empty() {
            for k in held.iter().filter(|k| !at.contains(k)) {
                let _ = send(k, &p, Vec::new());
            }
            return Ok(p);
        }
        // until their signed declines reach the book, this device leaves
        // them out itself
        for k in out {
            if let Some(r) = book.records.get_mut(&k) {
                r.room = None;
            }
        }
    }
    Err(why)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reach::Record;
    use commonty_storage::homes::{Kind, Statement};

    fn k(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n; 32])
    }
    fn pk(n: u8) -> Key {
        k(n).verifying_key().to_bytes()
    }
    fn with_room(book: &mut Book, n: u8, cpu: u64, mem: u64, others: bool, fleet: &[&str], t: u64) {
        let room = Room::signed(&k(n), cpu, mem, others, fleet.iter().map(|s| s.to_string()).collect(), t);
        book.take(Record { key: pk(n), addrs: vec![], addrs_at: 0, addrs_sig: None, relay: None, room: Some(room) });
    }
    // boxes 1, 2 in one house; 3, 4 in another; observer 5 alone saw both
    fn two_homes(t: u64) -> Book {
        let mut book = Book::default();
        let say = |kind, by: u8, a: u8, b: Option<u8>| {
            let key = k(by);
            Statement::signed(kind, &pk(by), pk(a), b.map(pk), t, &|m| Signer::sign(&key, m).to_bytes())
        };
        book.homes = vec![
            say(Kind::Same, 5, 1, Some(2)),
            say(Kind::Same, 5, 3, Some(4)),
            say(Kind::Saw, 1, 5, None),
        ];
        for n in 1..=5 {
            with_room(&mut book, n, 4000, 8 << 30, true, &["git"], t);
        }
        book
    }

    #[test]
    fn rooms_count_only_as_their_box_signed_them() {
        let t = now();
        let r = Room::signed(&k(1), 1000, 1 << 30, true, vec!["mail".into(), "git".into(), "git".into()], t);
        assert_eq!(r.fleet, vec!["git", "mail"]);
        assert!(r.valid(&pk(1), t));
        assert!(!r.valid(&pk(2), t));
        let back = Room::from_json(&r.to_json()).unwrap();
        assert_eq!(back, r);
        let mut more = r.clone();
        more.cpu_millis = 9000;
        assert!(!more.valid(&pk(1), t), "room made larger by whoever passed it on");
        assert!(!r.valid(&pk(1), t + ROOM_FRESH), "too old");
        let ahead = Room::signed(&k(1), 1000, 1, true, vec![], t + 3600);
        assert!(!ahead.valid(&pk(1), t));
        // through a record read back: kept, and a forged one dropped alone
        let worker = [0u8; 32];
        let rec = Record { key: pk(1), addrs: vec![], addrs_at: 0, addrs_sig: None, relay: None, room: Some(r.clone()) };
        assert_eq!(Record::from_json(&rec.to_json(), &worker, t).unwrap().room, Some(r));
        let mut v = rec.to_json();
        v["room"]["memory"] = json!(1);
        assert!(Record::from_json(&v, &worker, t).is_none());
    }

    #[test]
    fn fleet_copies_land_in_different_homes_and_go_round_a_decline() {
        let t = now();
        let mut book = two_homes(t);
        let keys: Vec<Key> = (1..=5).map(pk).collect();
        let homes = book.homes_of(&keys, &keys, t);
        let at = fleet_copies("git", 2, &book, &keys, t);
        assert_eq!(at.len(), 2);
        assert_eq!(homes::homes_used(&at, &homes), 2, "two copies, two homes");
        // the same on every node: order of statements does not matter
        let mut other = book.clone();
        other.homes.reverse();
        assert_eq!(fleet_copies("git", 2, &other, &keys, t), at);
        // a box that will not run it is placed around, in its own home's stead
        let first = at[0];
        let by = (1..=5).find(|n| pk(*n) == first).unwrap();
        book.merge(Book { declines: vec![Decline::signed(&k(by), fleet_service("git"), t)], ..Book::default() });
        let again = fleet_copies("git", 2, &book, &keys, t);
        assert!(!again.contains(&first));
        assert_eq!(again.len(), 2);
        // a decline by someone else for the box counts for nothing
        let forged = Decline { box_key: again[0], ..Decline::signed(&k(9), fleet_service("git"), t) };
        let mut b2 = book.clone();
        b2.merge(Book { declines: vec![forged], ..Book::default() });
        assert_eq!(fleet_copies("git", 2, &b2, &keys, t), again);
        // a box that does not offer the service never runs it
        assert!(fleet_copies("mail", 2, &book, &keys, t).is_empty());
        // a box's declines count for its newest MOST_DECLINES only
        let many: Vec<Decline> = (0..MOST_DECLINES as u64 + 10).map(|i| Decline::signed(&k(3), [i as u8; 32], t - i)).collect();
        let mut with_fleet = many.clone();
        let git_no = Decline::signed(&k(3), fleet_service("git"), t - 1000);
        with_fleet.push(git_no.clone());
        let fleet: BTreeSet<[u8; 32]> = [fleet_service("git")].into();
        let kept = newest_declines(with_fleet, t, &fleet);
        assert_eq!(kept.len(), MOST_DECLINES + 1);
        assert!(kept.contains(&git_no), "a fleet service's decline pushed out by members' placements");
        assert!(kept.iter().filter(|d| d.service != git_no.service).all(|d| d.at > t - MOST_DECLINES as u64));
        // and through the book, which knows the fleet services from the rooms
        let mut b = book.clone();
        b.merge(Book { declines: many.into_iter().chain([git_no.clone()]).collect(), ..Book::default() });
        assert!(b.declines.contains(&git_no));
    }

    #[test]
    fn member_copies_follow_the_choice_and_the_room() {
        let t = now();
        let mut book = two_homes(t);
        with_room(&mut book, 3, 100, 1 << 20, false, &[], t + 1);
        let keys: Vec<Key> = (1..=5).map(pk).collect();
        let mine: BTreeSet<Key> = [pk(1), pk(2)].into();
        let ask = Ask { service: [7; 32], want: 2, cpu_millis: 500, memory: 1 << 30, mine_only: false };
        let at = member_copies(&[30; 32], &ask, &book, &keys, &keys, &mine, &[], t);
        assert_eq!(at.len(), 2);
        assert!(!at.contains(&pk(3)), "no room and no hosting for others");
        let homes = book.homes_of(&keys, &keys, t);
        assert_eq!(homes::homes_used(&at, &homes), 2);
        let only = Ask { mine_only: true, ..ask.clone() };
        let at = member_copies(&[30; 32], &only, &book, &keys, &keys, &mine, &[], t);
        assert!(at.iter().all(|k| mine.contains(k)));
        // a placement as the device signs it
        let dev = k(20);
        let p = Placement::signed(&dev, [30; 32], &ask, 1, vec![pk(1), pk(4)], t);
        assert!(p.sig_ok());
        assert_eq!(Placement::from_json(&p.to_json()), Some(p.clone()));
        let mut moved = p.clone();
        moved.boxes = vec![pk(1), pk(3)];
        assert!(!moved.sig_ok());
    }

    fn engine(n: u8, owners: Vec<Key>, room: (u64, u64)) -> Arc<Copies> {
        let cfg = CopiesConfig { room: Some(room), fleet: vec![FleetService { name: "git".into(), want: 2, cpu_millis: 500, memory: 512 << 20, local: None }], ..CopiesConfig::default() };
        Copies::new(Arc::new(k(n)), Arc::new(Listed::default()), cfg, owners, None)
    }

    struct Pay(Mutex<Vec<[u8; 32]>>);
    impl Payment for Pay {
        fn units(&self, _: u64, _: u64) -> u32 {
            2
        }
        fn take(&self, copy: [u8; 32], tokens: Vec<String>, units: u32) -> Result<(), String> {
            if tokens.len() < units as usize {
                return Err("too few".into());
            }
            self.0.lock().unwrap().push(copy);
            Ok(())
        }
        fn refused(&self) -> Vec<[u8; 32]> {
            std::mem::take(&mut *self.0.lock().unwrap())
        }
        fn key(&self) -> Option<[u8; 32]> {
            None
        }
    }

    // a box runs what its owner's device signed; another member pays in
    // tokens; it declines what it cannot or will not run, and says so
    #[test]
    fn a_box_takes_signed_placements_and_declines_the_rest() {
        let t = now();
        let owner = k(40);
        let dev = k(41);
        let signers = Signers { owner: owner.verifying_key().to_bytes(), root: None, devices: vec![dev.verifying_key().to_bytes()] };
        let ask = Ask { service: [7; 32], want: 2, cpu_millis: 500, memory: 1 << 30, mine_only: false };
        let seven = copy_id(&signers.owner, &[7; 32]);
        let mine = engine(1, vec![signers.owner], (4000, 8 << 30));
        let p = Placement::signed(&dev, signers.owner, &ask, 1, vec![pk(1), pk(2)], t);
        assert_eq!(mine.take(p.clone(), vec![], &signers), Answer::Runs);
        assert_eq!(mine.take(p.clone(), vec![], &signers), Answer::Runs, "the same again");
        // a stranger's device: no
        let stranger = Placement::signed(&k(42), signers.owner, &ask, 2, vec![pk(1)], t);
        assert!(matches!(mine.take(stranger, vec![], &signers), Answer::Declined(_)));
        // an older one does not replace it
        let old = Placement::signed(&dev, signers.owner, &ask, 0, vec![pk(1)], t);
        assert!(matches!(mine.take(old, vec![], &signers), Answer::Declined(_)));
        // someone else's box asks for tokens, then runs it
        let theirs = engine(2, vec![], (4000, 8 << 30));
        // with no way to take tokens it declines
        assert!(matches!(theirs.take(p.clone(), vec![], &signers), Answer::Declined(_)));
        let pay = Arc::new(Pay(Mutex::new(vec![])));
        let _ = theirs.payment.set(pay.clone());
        assert_eq!(theirs.take(p.clone(), vec![], &signers), Answer::Tokens(2, None));
        assert!(matches!(theirs.take(p.clone(), vec!["a".into()], &signers), Answer::Declined(_)));
        assert_eq!(theirs.take(p.clone(), vec!["a".into(), "b".into()], &signers), Answer::Runs);
        assert!(theirs.placement(&seven).is_some());
        // a re-placement needing no more units rides on what was paid; one
        // needing more asks for the difference first
        let again = Placement::signed(&dev, signers.owner, &ask, 2, vec![pk(1), pk(2)], t);
        assert_eq!(theirs.take(again, vec![], &signers), Answer::Runs);
        struct More(Arc<Pay>);
        impl Payment for More {
            fn units(&self, _: u64, memory: u64) -> u32 {
                if memory > 1 << 30 { 5 } else { 2 }
            }
            fn take(&self, copy: [u8; 32], tokens: Vec<String>, units: u32) -> Result<(), String> {
                self.0.take(copy, tokens, units)
            }
            fn refused(&self) -> Vec<[u8; 32]> {
                Vec::new()
            }
            fn key(&self) -> Option<[u8; 32]> {
                Some([9; 32])
            }
        }
        let costly = engine(5, vec![], (4000, 8 << 30));
        let _ = costly.payment.set(Arc::new(More(Arc::new(Pay(Mutex::new(vec![]))))));
        let p5 = Placement::signed(&dev, signers.owner, &ask, 1, vec![pk(5)], t);
        assert_eq!(costly.take(p5.clone(), vec![], &signers), Answer::Tokens(2, Some([9; 32])));
        assert_eq!(costly.take(p5, vec!["a".into(), "b".into()], &signers), Answer::Runs);
        let bigger = Placement::signed(&dev, signers.owner, &Ask { memory: 2 << 30, ..ask.clone() }, 2, vec![pk(5)], t);
        assert_eq!(costly.take(bigger.clone(), vec![], &signers), Answer::Tokens(3, Some([9; 32])), "only the difference, and never free");
        // nor through another copy: a larger placement passed on is not taken
        costly.newer(bigger.clone(), &signers);
        assert_eq!(costly.placement(&seven).unwrap().memory, 1 << 30);
        let fewer = Placement::signed(&dev, signers.owner, &Ask { memory: 1 << 29, ..ask.clone() }, 3, vec![pk(5)], t);
        costly.newer(fewer, &signers);
        assert_eq!(costly.placement(&seven).unwrap().memory, 1 << 29);
        let mine_now = Placement::signed(&dev, signers.owner, &Ask { memory: 1 << 29, mine_only: true, ..ask.clone() }, 4, vec![pk(5)], t);
        costly.newer(mine_now, &signers);
        assert!(!costly.placement(&seven).unwrap().mine_only, "a changed choice passed on is not taken");
        assert_eq!(costly.take(bigger, vec!["c".into(), "d".into(), "e".into()], &signers), Answer::Declined("an older placement".into()));
        // tokens refused at the check: the copy goes, and the box declines
        theirs.round();
        assert!(theirs.placement(&seven).is_none());
        let first = theirs.listed.book().declines.iter().find(|d| d.service == seven && d.box_key == pk(2)).cloned().unwrap();
        // not signed again every round: only as it nears its end
        std::thread::sleep(std::time::Duration::from_millis(1100));
        theirs.round();
        let again = theirs.listed.book().declines.iter().find(|d| d.service == seven && d.box_key == pk(2)).cloned().unwrap();
        assert_eq!(again.at, first.at);
        // and the refused copy is not taken back
        assert!(matches!(theirs.take(p.clone(), vec!["x".into(), "y".into()], &signers), Answer::Declined(_)));
        // nor a new copy of the same member's under another id, while it stands
        let dodge = Placement::signed(&dev, signers.owner, &Ask { service: [8; 32], ..ask.clone() }, 1, vec![pk(2)], t);
        assert!(matches!(theirs.take(dodge, vec!["x".into(), "y".into()], &signers), Answer::Declined(_)));
        // another member naming the same service id is a copy of its own,
        // neither refused for the first member's tokens nor theirs to take
        let other = k(43);
        let others = Signers { owner: other.verifying_key().to_bytes(), root: None, devices: vec![other.verifying_key().to_bytes()] };
        let same_id = Placement::signed(&other, others.owner, &ask, 1, vec![pk(2)], t);
        assert_eq!(theirs.take(same_id, vec![], &others), Answer::Tokens(2, None));
        assert_ne!(copy_id(&others.owner, &[7; 32]), seven);
        // entries from before copies were keyed by member: moved once to
        // the copy that holds the raw id, never another member's; an id that
        // is a held copy's own stays; two members on one raw id are guessed
        // at for neither and both are refused new paid copies
        type Renames = Vec<([u8; 32], [u8; 32])>;
        struct Legacy(Mutex<(Vec<[u8; 32]>, Option<Renames>)>);
        impl Payment for Legacy {
            fn units(&self, _: u64, _: u64) -> u32 {
                1
            }
            fn take(&self, _: [u8; 32], _: Vec<String>, _: u32) -> Result<(), String> {
                Ok(())
            }
            fn refused(&self) -> Vec<[u8; 32]> {
                Vec::new()
            }
            fn key(&self) -> Option<[u8; 32]> {
                None
            }
            fn legacy_ids(&self) -> Vec<[u8; 32]> {
                let s = self.0.lock().unwrap();
                if s.1.is_some() { Vec::new() } else { s.0.clone() }
            }
            fn migrated(&self, renames: &[([u8; 32], [u8; 32])]) {
                let mut s = self.0.lock().unwrap();
                if s.1.is_none() {
                    s.1 = Some(renames.to_vec());
                }
            }
        }
        let mig = engine(8, vec![], (4000, 8 << 30));
        let p21 = Placement::signed(&dev, signers.owner, &Ask { service: [21; 32], ..ask.clone() }, 1, vec![pk(8)], t);
        let a22 = Placement::signed(&dev, signers.owner, &Ask { service: [22; 32], ..ask.clone() }, 1, vec![pk(8)], t);
        let b22 = Placement::signed(&other, others.owner, &Ask { service: [22; 32], ..ask.clone() }, 1, vec![pk(8)], t);
        let p23 = Placement::signed(&dev, signers.owner, &Ask { service: [23; 32], ..ask.clone() }, 1, vec![pk(8)], t);
        let own23 = copy_id(&signers.owner, &[23; 32]);
        let _ = mig.payment.set(Arc::new(Pay(Mutex::new(vec![]))));
        for (p, s) in [(&p21, &signers), (&a22, &signers), (&b22, &others), (&p23, &signers)] {
            assert_eq!(mig.take(p.clone(), vec!["a".into(), "b".into()], s), Answer::Runs);
        }
        let legacy = Arc::new(Legacy(Mutex::new((vec![[21; 32], [22; 32], own23, [24; 32]], None))));
        let mig = Copies::new(Arc::new(k(8)), mig.listed.clone(), mig.cfg.clone(), vec![], None);
        for (p, s) in [(&p21, &signers), (&a22, &signers), (&b22, &others), (&p23, &signers)] {
            mig.held().insert(p.copy(), p.clone());
            let _ = s;
        }
        let _ = mig.payment.set(legacy.clone());
        mig.migrate_payment();
        assert_eq!(legacy.0.lock().unwrap().1, Some(vec![([21; 32], copy_id(&signers.owner, &[21; 32]))]));
        // no copy touched; both members of the shared id refused new paid copies
        assert_eq!(mig.held().len(), 4);
        let new_a = Placement::signed(&dev, signers.owner, &Ask { service: [30; 32], ..ask.clone() }, 1, vec![pk(8)], t);
        let new_b = Placement::signed(&other, others.owner, &Ask { service: [30; 32], ..ask.clone() }, 1, vec![pk(8)], t);
        assert!(matches!(mig.take(new_a, vec!["a".into(), "b".into()], &signers), Answer::Declined(_)));
        assert!(matches!(mig.take(new_b, vec!["a".into(), "b".into()], &others), Answer::Declined(_)));
        // done once: a restart asks nothing again
        mig.migrate_payment();
        assert_eq!(legacy.0.lock().unwrap().1.as_ref().unwrap().len(), 1);
        // a refusal whose copy is gone still stands for that copy
        let gone = engine(9, vec![], (4000, 8 << 30));
        let pay9 = Arc::new(Pay(Mutex::new(vec![copy_id(&signers.owner, &[40; 32])])));
        let _ = gone.payment.set(pay9);
        gone.round();
        let p40 = Placement::signed(&dev, signers.owner, &Ask { service: [40; 32], ..ask.clone() }, 1, vec![pk(9)], t);
        assert!(matches!(gone.take(p40, vec!["a".into(), "b".into()], &signers), Answer::Declined(_)));
        // one member pays for at most PAID_PER_OWNER copies on another's box
        let many = engine(7, vec![], (1_000_000, 1 << 50));
        let _ = many.payment.set(Arc::new(Pay(Mutex::new(vec![]))));
        let small = Ask { cpu_millis: 1, memory: 1, ..ask.clone() };
        for i in 0..PAID_PER_OWNER as u8 {
            let p = Placement::signed(&dev, signers.owner, &Ask { service: [150 + i; 32], ..small.clone() }, 1, vec![pk(7)], t);
            assert_eq!(many.take(p, vec!["a".into(), "b".into()], &signers), Answer::Runs);
        }
        let more = Placement::signed(&dev, signers.owner, &Ask { service: [149; 32], ..small.clone() }, 1, vec![pk(7)], t);
        assert!(matches!(many.take(more, vec!["a".into(), "b".into()], &signers), Answer::Declined(_)));
        // My hardware only on another member's box: declined
        let only = Placement::signed(&dev, signers.owner, &Ask { mine_only: true, ..ask.clone() }, 3, vec![pk(2)], t);
        assert!(matches!(theirs.take(only, vec![], &signers), Answer::Declined(_)));
        // one member's device cannot fill the book with this box's declines
        let flood = engine(6, vec![], (100, 1 << 20));
        flood.sign_room(t);
        for i in 0..20u8 {
            let p = Placement::signed(&dev, signers.owner, &Ask { service: [100 + i; 32], ..ask.clone() }, 1, vec![pk(6)], t);
            assert!(matches!(flood.take(p, vec![], &signers), Answer::Declined(_)));
        }
        assert_eq!(flood.listed.book().declines.len(), DECLINES_PER_OWNER);
        // no room
        let tight = engine(3, vec![signers.owner], (100, 1 << 20));
        let p3 = Placement::signed(&dev, signers.owner, &ask, 1, vec![pk(3)], t);
        assert!(matches!(tight.take(p3, vec![], &signers), Answer::Declined(_)));
        // past the owner's 60% share
        let shared = engine(4, vec![signers.owner], (1000, 4 << 30));
        let big = Placement::signed(&dev, signers.owner, &Ask { mine_only: true, cpu_millis: 700, ..ask.clone() }, 1, vec![pk(4)], t);
        assert!(matches!(shared.take(big, vec![], &signers), Answer::Declined(_)));
    }

    // a box runs a fleet service only where the book names it, and says
    // what it runs for the agent
    #[test]
    fn a_box_runs_a_fleet_service_only_where_named() {
        let dir = tempfile::TempDir::new().unwrap();
        let cfg = CopiesConfig { room: Some((4000, 8 << 30)), fleet: vec![FleetService { name: "git".into(), want: 2, cpu_millis: 500, memory: 512 << 20, local: None }], ..CopiesConfig::default() };
        let c = Copies::new(Arc::new(k(1)), Arc::new(Listed::default()), cfg, vec![], Some(dir.path().to_path_buf()));
        // alone, it is the one box the function can name
        assert_eq!(c.round(), vec!["git".to_string()]);
        let written: Value = serde_json::from_slice(&std::fs::read(dir.path().join(DECISIONS)).unwrap()).unwrap();
        assert_eq!(written["run"], json!(["git"]));
        assert!(c.listed.book().records[&pk(1)].room.is_some());
        // with no room it declines instead, and the book says so
        let cfg = CopiesConfig { room: Some((100, 1 << 20)), fleet: vec![FleetService { name: "git".into(), want: 2, cpu_millis: 500, memory: 512 << 20, local: None }], ..CopiesConfig::default() };
        let c = Copies::new(Arc::new(k(2)), Arc::new(Listed::default()), cfg, vec![], None);
        assert!(c.round().is_empty());
        assert!(c.listed.book().declines.iter().any(|d| d.service == fleet_service("git")));
        assert!(c.round().is_empty(), "placed around itself");
    }

    // the canary: a placement never goes through the Cloudflare relay, so
    // the Worker never sees which boxes hold copies of one thing
    #[test]
    fn a_device_never_places_through_the_cloudflare_relay() {
        let t = now();
        let book = two_homes(t);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let boxes: Vec<Reached> = (1..=5).map(|n| Reached { key: pk(n), routes: vec![crate::remote::Route::Relay(url.clone())] }).collect();
        let keys: Vec<Key> = (1..=5).map(pk).collect();
        let ask = Ask { service: [7; 32], want: 2, cpu_millis: 100, memory: 1 << 20, mine_only: false };
        let r = place_member(Arc::new(k(20)), [30; 32], &ask, 1, &book, &boxes, &keys, &BTreeSet::new(), &[], None, &mut |_, _| Vec::new());
        assert!(r.is_err());
        assert!(listener.accept().is_err(), "the relay was asked");
    }

}
