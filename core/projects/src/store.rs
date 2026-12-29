//! The engine-neutral store (docs/design/projects.md, Build plan): a team's
//! changes, each one register write signed by a device, merged by the same
//! rule on every device. A register keeps the counted write with the
//! highest stamp (Lamport time, then peer), so different fields of one issue
//! both stay and one field keeps the later; labels are a register each, so
//! adding and removing merge per label; relations, comments and links are
//! records keyed by their own id. Which writes count is judged here, from
//! the signer's rung at the change's access position and the team's roles
//! (P3); the sub-issue tree never holds a loop.
//!
//! `Log` says where the changes are: `MemoryLog` in tests, core's saves in the
//! app (app/projects), Records later; nothing above this module changes.
use crate::model::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

mod extras;
pub use extras::{cost_id, rate_id, time_id};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Stamp {
    pub lamport: u64,
    pub peer: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Entity {
    Team,
    Status,
    Label,
    Role,
    Person,
    Issue,
    Relation,
    Project,
    Milestone,
    Update,
    Cycle,
    View,
    Comment,
    Template,
    /// a link to Git, Pages, Files or Photos (links.rs)
    Link,
    /// hours logged (Time, costs and budgets)
    Time,
    /// a custom field's definition
    Field,
    /// the money boundary's records, kept in its own store
    Rate,
    Cost,
    Budget,
}

impl Entity {
    /// Registers that judging reads: a change to one judges everything again
    fn settles(self) -> bool {
        matches!(self, Entity::Team | Entity::Status | Entity::Label | Entity::Role | Entity::Person | Entity::Template | Entity::Field)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Key {
    pub entity: Entity,
    pub id: String,
    pub field: String,
}

impl Key {
    pub fn new(entity: Entity, id: &str, field: &str) -> Key {
        Key { entity, id: id.into(), field: field.into() }
    }
}

/// One register write, as a device signed it. The store layer under it has
/// checked the signature and that `device` is `author`'s; `position` is the
/// access record change the write is judged at (accounts.md, The access
/// record), never one the signer picks
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub stamp: Stamp,
    pub author: String,
    pub device: String,
    /// the writer's clock, seconds since 1970
    pub at: i64,
    pub position: u64,
    pub key: Key,
    pub value: Value,
}

impl Change {
    fn digest(&self) -> [u8; 32] {
        *blake3::hash(&serde_json::to_vec(self).unwrap_or_default()).as_bytes()
    }
}

/// A device's peer number in a team: made from its key and the team, so a
/// change counts only under the peer of the device that signed it (as Pages'
/// T5)
pub fn peer_of(device: &str, team: &str) -> u64 {
    let mut h = blake3::Hasher::new_derive_key("commonty projects peer v1");
    h.update(device.as_bytes());
    h.update(&[0]);
    h.update(team.as_bytes());
    let b = h.finalize();
    u64::from_le_bytes(b.as_bytes()[..8].try_into().unwrap_or([0; 8]))
}

/// A person the team's access record names
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub account: String,
    pub name: String,
    pub kind: Kind,
}

impl Person {
    /// Whether a text's @word means them
    pub fn is(&self, word: &str) -> bool {
        self.account.eq_ignore_ascii_case(word) || self.name.eq_ignore_ascii_case(word)
    }
}

/// What the access record says (accounts.md, Access): a person's rung at a
/// position of the team's record, their kind, and who is in the team
pub trait Access: Send + Sync {
    fn rung(&self, account: &str, position: u64) -> Rung;
    fn kind(&self, account: &str) -> Kind;
    fn people(&self) -> Vec<Person>;
    /// The place in the record a change written now is judged at
    fn position(&self) -> u64 {
        0
    }
    /// whether the account's newest chain lists the device
    fn holds(&self, account: &str, device: &str) -> bool;
}

/// Asked for a rung as the record is now, not as it was at some place in it
pub const NOW: u64 = u64::MAX;

/// The users Worker's signature on a block of numbers (Numbers)
pub trait BlockCheck: Send + Sync {
    fn valid(&self, block: &crate::numbers::Block) -> bool;
}

pub enum Inserted {
    New(usize),
    Known,
    /// a peer signed two changes with one stamp: the one with the lower
    /// digest is kept on every device
    Replaced(usize),
}

/// Where a team's changes are kept
pub trait Log: Send {
    fn insert(&mut self, c: Change) -> Inserted;
    fn changes(&self) -> &[Change];
    /// The change a stamp names
    fn find(&self, stamp: Stamp) -> Option<&Change>;
    /// Ok once everything written on this device is where it is kept (on the
    /// disk); after an Err it is still held, and asked again it is tried again
    fn keep(&mut self) -> Result<(), String>;
}

#[derive(Default)]
pub struct MemoryLog {
    changes: Vec<Change>,
    at: HashMap<Stamp, usize>,
}

impl Log for MemoryLog {
    fn insert(&mut self, c: Change) -> Inserted {
        if let Some(&i) = self.at.get(&c.stamp) {
            if self.changes[i] == c || self.changes[i].digest() <= c.digest() {
                return Inserted::Known;
            }
            self.changes[i] = c;
            return Inserted::Replaced(i);
        }
        self.at.insert(c.stamp, self.changes.len());
        self.changes.push(c);
        Inserted::New(self.changes.len() - 1)
    }
    fn changes(&self) -> &[Change] {
        &self.changes
    }
    fn find(&self, stamp: Stamp) -> Option<&Change> {
        self.at.get(&stamp).map(|&i| &self.changes[i])
    }
    fn keep(&mut self) -> Result<(), String> {
        Ok(())
    }
}

/// How an issue came to be: made by its creator (its id from their account
/// and a nonce), or a recurring issue (its id from its template and day)
enum Create {
    Own,
    Occurrence { author: String, position: u64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reg {
    pub stamp: Stamp,
    pub value: Value,
    pub author: String,
    pub device: String,
    pub at: i64,
    pub position: u64,
}

/// Which of two edits of one field stands: the one this puts last, on every
/// device. The one place that says so: the registers and the activity's order
/// both ask here. Now by the stamp alone, so of two edits made apart the one
/// from the device that had seen more changes stands, whatever the writers'
/// clocks (`_at`) say
fn standing(stamp: Stamp, _at: i64) -> impl Ord {
    stamp
}

/// A team's field in which a device says that its changes up to a Lamport time
/// have reached the account's storage, with its peer after it (Numbers)
const SENT: &str = "sent:";

pub fn sent_field(peer: u64) -> String {
    format!("{SENT}{peer:016x}")
}

pub(crate) fn is_sent(field: &str) -> bool {
    field.starts_with(SENT)
}

/// The longest a writer's clock may be ahead of the reader's (P15)
pub const SKEW: i64 = 300;

/// One line of an issue's activity
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Activity {
    pub who: String,
    pub field: String,
    pub from: Value,
    pub to: Value,
    pub at: i64,
}

/// A team: its changes, the registers they make, and the issues read from
/// them
pub struct Team {
    pub id: String,
    log: Box<dyn Log>,
    access: Arc<dyn Access>,
    blocks: Arc<dyn BlockCheck>,
    regs: BTreeMap<Key, Reg>,
    by_entity: HashMap<(Entity, String), Vec<usize>>,
    received: Vec<i64>,
    lamport: u64,
    issues: HashMap<String, Issue>,
    numbers: HashMap<u64, HashSet<String>>,
    /// every number an issue was ever given: by issue in the order of the
    /// claims, with the reader's clock when each came, and by number
    given: HashMap<String, Vec<(Stamp, u64, i64)>>,
    ever: BTreeMap<u64, Vec<(Stamp, String)>>,
    /// what each device said had reached the account's storage: the word's
    /// stamp, and the Lamport time up to which
    sent: HashMap<u64, Vec<(Stamp, u64)>>,
    parents: std::cell::RefCell<Option<Arc<HashMap<String, String>>>>,
    /// Git's records as this device holds them, for status changes that
    /// cite a pull request (P9)
    git: Arc<dyn crate::links::GitView>,
    /// moves on with every change taken, for the window's caches
    pub version: u64,
}

impl Team {
    pub fn new(id: &str, log: Box<dyn Log>, access: Arc<dyn Access>, blocks: Arc<dyn BlockCheck>) -> Team {
        Team::open(id, log, access, blocks, 0)
    }

    /// A team whose log holds changes already, read at the reader's clock `now`
    pub fn open(id: &str, log: Box<dyn Log>, access: Arc<dyn Access>, blocks: Arc<dyn BlockCheck>, now: i64) -> Team {
        let mut t = Team {
            id: id.into(),
            log,
            access,
            blocks,
            regs: BTreeMap::new(),
            by_entity: HashMap::new(),
            received: Vec::new(),
            lamport: 0,
            issues: HashMap::new(),
            numbers: HashMap::new(),
            given: HashMap::new(),
            ever: BTreeMap::new(),
            sent: HashMap::new(),
            parents: Default::default(),
            git: Arc::new(crate::links::NoGit),
            version: 0,
        };
        t.received = vec![now; t.log.changes().len()];
        t.rebuild();
        t
    }

    /// What this device holds of Git: a status change citing a pull request
    /// is judged again against it
    pub fn set_git(&mut self, git: Arc<dyn crate::links::GitView>) {
        self.git = git;
        self.rebuild();
    }

    pub fn git(&self) -> &Arc<dyn crate::links::GitView> {
        &self.git
    }

    /// Git's records moved on: judged again
    pub fn git_changed(&mut self) {
        self.rebuild();
    }

    pub fn access(&self) -> &Arc<dyn Access> {
        &self.access
    }

    pub fn changes(&self) -> &[Change] {
        self.log.changes()
    }

    /// Writes made on this device: stamped after everything it holds
    pub fn write(&mut self, device: &str, author: &str, position: u64, at: i64, writes: Vec<(Key, Value)>) -> Vec<Change> {
        let peer = peer_of(device, &self.id);
        let mut out = Vec::with_capacity(writes.len());
        for (key, value) in writes {
            self.lamport += 1;
            let c = Change { stamp: Stamp { lamport: self.lamport, peer }, author: author.into(), device: device.into(), at, position, key, value };
            out.push(c.clone());
            self.take(c, at);
        }
        out
    }

    /// Everything written here is kept (`Log::keep`)
    pub fn keep(&mut self) -> Result<(), String> {
        self.log.keep()
    }

    /// Every number an issue was given, with its block and the device that
    /// wrote it
    pub fn numbers_given(&self) -> impl Iterator<Item = (u64, crate::numbers::Block, &str)> {
        self.log.changes().iter().filter(|c| c.key.entity == Entity::Issue && c.key.field == "number").filter_map(|c| {
            Some((c.value.get("n")?.as_u64()?, serde_json::from_value(c.value.get("block")?.clone()).ok()?, c.device.as_str()))
        })
    }

    /// Changes from elsewhere, taken at the reader's clock `now`
    pub fn receive(&mut self, changes: impl IntoIterator<Item = Change>, now: i64) {
        for c in changes {
            self.take(c, now);
        }
    }

    fn take(&mut self, c: Change, now: i64) {
        match self.log.insert(c) {
            Inserted::Known => {}
            Inserted::Replaced(_) => {
                self.rebuild();
            }
            Inserted::New(i) => {
                self.received.push(now);
                self.version += 1;
                let c = self.log.changes()[i].clone();
                self.lamport = self.lamport.max(c.stamp.lamport);
                self.by_entity.entry((c.key.entity, c.key.id.clone())).or_default().push(i);
                if c.key.entity == Entity::Update && c.key.field == "update" {
                    // it may say who posted it, by which all of it is judged
                    self.rebuild_entity(Entity::Update, &c.key.id.clone());
                    return;
                }
                if !self.allowed(&c) {
                    return;
                }
                if self.note(&c, now) {
                    return;
                }
                if !self.put(&c) {
                    return;
                }
                if c.key.entity.settles() {
                    self.rebuild();
                } else if c.key.field == "created" {
                    // the entity's other writes are judged again with its
                    // creator known (and its creating device, whose number
                    // counts)
                    self.rebuild_entity(c.key.entity, &c.key.id.clone());
                } else {
                    self.touched(&c.key);
                }
            }
        }
    }

    // the register write if it is the newest counted one; for `created`
    // the oldest counted one: the first create stands, never a later one
    fn put(&mut self, c: &Change) -> bool {
        if let Some(r) = self.regs.get(&c.key) {
            let stays = if c.key.field == "created" { r.stamp <= c.stamp } else { standing(r.stamp, r.at) >= standing(c.stamp, c.at) };
            if stays {
                return false;
            }
        }
        self.regs.insert(
            c.key.clone(),
            Reg { stamp: c.stamp, value: c.value.clone(), author: c.author.clone(), device: c.device.clone(), at: c.at, position: c.position },
        );
        true
    }

    // what numbering reads of a counted write, whether or not it is the newest
    // of its register. True: that is all it is, no register
    fn note(&mut self, c: &Change, came: i64) -> bool {
        if c.key.entity == Entity::Team && c.key.field.starts_with(SENT) {
            let upto = c.value.as_u64().unwrap_or(0);
            let all = self.sent.entry(c.stamp.peer).or_default();
            let at = all.partition_point(|s| s.0 < c.stamp);
            if all.get(at).is_none_or(|s| s.0 != c.stamp) {
                all.insert(at, (c.stamp, upto));
            }
            return true;
        }
        if c.key.entity == Entity::Issue && c.key.field == "number" {
            if let Some(n) = self.number_of(&c.value, &c.device) {
                let all = self.given.entry(c.key.id.clone()).or_default();
                let at = all.partition_point(|g| g.0 < c.stamp);
                if all.get(at).is_none_or(|g| g.0 != c.stamp) {
                    all.insert(at, (c.stamp, n, came));
                    self.ever.entry(n).or_default().push((c.stamp, c.key.id.clone()));
                }
            }
        }
        false
    }

    // which of two claims to one number is first: one its device said had
    // reached the storage before one it had not said so of, then the earlier
    // said. A device says so only when it has read what was there, so one
    // that comes back late says it after, and takes no number away from an
    // issue others have seen under it
    fn rank(&self, claim: Stamp) -> (bool, Stamp) {
        match self.sent.get(&claim.peer).and_then(|all| all.iter().find(|s| s.1 >= claim.lamport)) {
            Some(s) => (false, s.0),
            None => (true, claim),
        }
    }

    fn claim_of(&self, id: &str) -> Option<Stamp> {
        self.reg(&Key::new(Entity::Issue, id, "number")).map(|r| r.stamp)
    }

    /// Whether an issue's number is also another's that keeps it: this one is
    /// given a new number. The same on every device that holds the same
    /// changes
    pub fn yields(&self, id: &str) -> bool {
        let Some(all) = self.issues.get(id).and_then(|i| i.number).and_then(|n| self.numbers.get(&n)).filter(|all| all.len() > 1) else {
            return false;
        };
        let rank = |i: &str| self.claim_of(i).map(|c| (self.rank(c), i.to_string()));
        let mine = rank(id);
        all.iter().any(|o| o != id && rank(o) < mine)
    }

    /// The issues ever called `n`, for a key someone wrote down: the one that
    /// keeps the number first, then those that had it once
    pub fn called(&self, n: u64) -> Vec<String> {
        let mut out: Vec<(bool, (bool, Stamp), &String)> = vec![];
        for (stamp, id) in self.ever.get(&n).into_iter().flatten() {
            let now = self.issues.get(id).is_some_and(|i| i.number == Some(n));
            if !out.iter().any(|o| o.2 == id) {
                out.push((!now, self.rank(*stamp), id));
            }
        }
        out.sort();
        out.into_iter().map(|o| o.2.clone()).collect()
    }

    /// Whether the numbers of a block are still this device's to give: not
    /// when another device gave some of them first
    pub fn keeps_block(&self, first: u64, last: u64, peer: u64) -> bool {
        let firsts = |mine: bool| self.ever.range(first..=last).flat_map(|(_, all)| all).filter(|c| (c.0.peer == peer) == mine).map(|c| self.rank(c.0)).min();
        match (firsts(true), firsts(false)) {
            (_, None) => true,
            (None, Some(_)) => false,
            (Some(mine), Some(other)) => mine < other,
        }
    }

    /// When this device first heard of an issue's number, by its own clock
    pub fn number_came(&self, id: &str) -> Option<i64> {
        self.given.get(id)?.last().map(|g| g.2)
    }

    /// Up to which Lamport time this device's numbers wait to be said sent;
    /// None when all are
    pub fn numbers_unsaid(&self, peer: u64) -> Option<u64> {
        let newest = self.given.values().flatten().filter(|g| g.0.peer == peer).map(|g| g.0.lamport).max()?;
        let said = self.sent.get(&peer).into_iter().flatten().map(|s| s.1).max().unwrap_or(0);
        (newest > said).then_some(newest)
    }

    fn touched(&mut self, key: &Key) {
        self.version += 1;
        if key.entity == Entity::Issue {
            if key.field == "parent" || key.field == "deleted" || key.field == "created" {
                self.parents.replace(None);
            }
            self.materialize(&key.id.clone());
        }
    }

    /// Everything judged and merged again from the changes (settings,
    /// statuses or roles changed, or a stamp was signed twice)
    fn rebuild(&mut self) {
        self.regs.clear();
        self.by_entity.clear();
        self.issues.clear();
        self.numbers.clear();
        self.given.clear();
        self.ever.clear();
        self.sent.clear();
        self.parents.replace(None);
        self.version += 1;
        let all: Vec<Change> = self.log.changes().to_vec();
        self.received.resize(all.len(), 0);
        for (i, c) in all.iter().enumerate() {
            self.lamport = self.lamport.max(c.stamp.lamport);
            self.by_entity.entry((c.key.entity, c.key.id.clone())).or_default().push(i);
        }
        // settings first (judged by the access record alone), then who
        // created what, then the rest
        let phase = |c: &Change| {
            if c.key.entity == Entity::Template {
                1
            } else if c.key.entity.settles() {
                0
            } else if c.key.field == "created" {
                2
            } else {
                3
            }
        };
        // roles and people are judged by the access record only, so their
        // order among themselves does not matter; statuses and team settings
        // are judged the same way
        for p in 0..4 {
            for (i, c) in all.iter().enumerate().filter(|(_, c)| phase(c) == p) {
                if self.allowed(c) && !self.note(c, self.received[i]) {
                    self.put(c);
                }
            }
        }
        let ids: Vec<String> = self.regs.keys().filter(|k| k.entity == Entity::Issue).map(|k| k.id.clone()).collect::<HashSet<_>>().into_iter().collect();
        for id in ids {
            self.materialize(&id);
        }
    }

    fn rebuild_entity(&mut self, entity: Entity, id: &str) {
        let lo = Key::new(entity, id, "");
        let keys: Vec<Key> = self.regs.range(lo..).take_while(|(k, _)| k.entity == entity && k.id == id).map(|(k, _)| k.clone()).collect();
        for k in keys {
            if k.field != "created" {
                self.regs.remove(&k);
            }
        }
        let idx = self.by_entity.get(&(entity, id.to_string())).cloned().unwrap_or_default();
        let all = self.log.changes();
        let cs: Vec<(Change, i64)> = idx.iter().map(|&i| (all[i].clone(), self.received[i])).filter(|(c, _)| c.key.field != "created").collect();
        for (c, came) in cs {
            if self.allowed(&c) && !self.note(&c, came) {
                self.put(&c);
            }
        }
        self.touched(&Key::new(entity, id, "created"));
    }

    pub fn reg(&self, key: &Key) -> Option<&Reg> {
        self.regs.get(key)
    }

    /// An entity's registers, field by field
    pub fn fields(&self, entity: Entity, id: &str) -> impl Iterator<Item = (&str, &Reg)> {
        let lo = Key::new(entity, id, "");
        let id = id.to_string();
        self.regs.range(lo..).take_while(move |(k, _)| k.entity == entity && k.id == id).map(|(k, r)| (k.field.as_str(), r))
    }

    /// The ids of an entity kind that have any register
    pub fn ids(&self, entity: Entity) -> Vec<String> {
        let lo = Key::new(entity, "", "");
        let mut out: Vec<String> = Vec::new();
        for (k, _) in self.regs.range(lo..).take_while(|(k, _)| k.entity == entity) {
            if out.last() != Some(&k.id) {
                out.push(k.id.clone());
            }
        }
        out
    }

    pub(crate) fn val(&self, entity: Entity, id: &str, field: &str) -> Option<&Value> {
        self.regs.get(&Key::new(entity, id, field)).map(|r| &r.value).filter(|v| !v.is_null())
    }

    fn text(&self, entity: Entity, id: &str, field: &str) -> String {
        self.val(entity, id, field).and_then(|v| v.as_str()).unwrap_or("").to_string()
    }

    // ---- judging (P3) ----

    pub fn settings(&self) -> Settings {
        let mut s = Settings::default();
        for (f, r) in self.fields(Entity::Team, "") {
            let v = &r.value;
            match f {
                "name" => s.name = v.as_str().unwrap_or("").into(),
                "prefix" => s.prefix = v.as_str().unwrap_or("").into(),
                "estimates" => s.estimates = serde_json::from_value(v.clone()).unwrap_or_default(),
                "cycleWeeks" => s.cycle_weeks = v.as_u64().unwrap_or(0).min(8) as u32,
                "cycleStart" => s.cycle_start = serde_json::from_value(v.clone()).ok(),
                "calendar" => s.calendar = serde_json::from_value(v.clone()).unwrap_or_default(),
                "guestIssues" => s.guest_issues = v.as_bool().unwrap_or(true),
                "private" => s.private = v.as_bool().unwrap_or(false),
                "branch" => s.branch = v.as_str().unwrap_or("").into(),
                "workload" => s.workload = v.as_bool().unwrap_or(false),
                "archiveMonths" => s.archive_months = v.as_u64().unwrap_or(3).clamp(1, 120) as u32,
                _ => {}
            }
        }
        s
    }

    pub fn roles(&self) -> Vec<Role> {
        let mut out = default_roles();
        for id in self.ids(Entity::Role) {
            let Some(v) = self.val(Entity::Role, &id, "role") else {
                out.retain(|r| r.id != id);
                continue;
            };
            if let Ok(mut r) = serde_json::from_value::<Role>(v.clone()) {
                r.id = id.clone();
                out.retain(|x| x.id != id);
                out.push(r);
            }
        }
        out
    }

    /// The role a person holds: theirs if set and still defined, else the
    /// default for their rung
    pub fn role_of(&self, account: &str, rung: Rung) -> Role {
        let roles = self.roles();
        if let Some(id) = self.val(Entity::Person, account, "role").and_then(|v| v.as_str()) {
            if let Some(r) = roles.iter().find(|r| r.id == id) {
                return r.clone();
            }
        }
        let id = match rung {
            Rung::Owner | Rung::Manage => "admin",
            Rung::Write => "member",
            Rung::Comment => "commenter",
            _ => "viewer",
        };
        roles.into_iter().find(|r| r.id == id).unwrap_or_else(|| Role { id: id.into(), name: id.into(), rung, limits: vec![] })
    }

    fn status_gone(&self, id: &str) -> bool {
        self.val(Entity::Status, id, "deleted").and_then(|v| v.as_bool()) == Some(true)
    }

    /// The team's statuses. The last ones of a kind, taken away on two devices
    /// at once, stay: every issue has one to be shown under
    pub fn statuses(&self) -> Vec<Status> {
        let ids = self.ids(Entity::Status);
        let left: HashSet<String> = ids.iter().filter(|id| !self.status_gone(id)).map(|id| self.text(Entity::Status, id, "kind")).collect();
        let mut out: Vec<Status> = ids
            .into_iter()
            .filter(|id| !self.status_gone(id) || !left.contains(&self.text(Entity::Status, id, "kind")))
            .filter_map(|id| {
                let kind = StatusKind::parse(&self.text(Entity::Status, &id, "kind"))?;
                Some(Status {
                    name: self.text(Entity::Status, &id, "name"),
                    order: self.text(Entity::Status, &id, "order"),
                    wip: self.val(Entity::Status, &id, "wip").and_then(|v| v.as_u64()).map(|n| n.min(10_000) as u32),
                    kind,
                    id,
                })
            })
            .collect();
        out.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.order.cmp(&b.order)).then(a.id.cmp(&b.id)));
        out
    }

    pub fn status_kind(&self, id: &str) -> Option<StatusKind> {
        StatusKind::parse(&self.text(Entity::Status, id, "kind"))
    }

    pub fn triage_status(&self) -> Option<String> {
        self.statuses().into_iter().find(|s| s.kind == StatusKind::Triage).map(|s| s.id)
    }

    // the rung the record gives, and Manage for whoever made a shared team
    // for as long as they may write in it
    fn base(&self, account: &str, position: u64) -> Rung {
        let rung = self.access.rung(account, position);
        let made = || self.reg(&Key::new(Entity::Team, "", "founder")).is_some_and(|r| r.author == account);
        if rung == Rung::Write && self.access.kind(account) == Kind::Person && made() { Rung::Manage } else { rung }
    }

    /// A person's rung here as their role narrows it
    pub fn rung_of(&self, account: &str, position: u64) -> (Rung, Role) {
        let rung = self.base(account, position);
        let role = self.role_of(account, rung);
        (rung.min(role.rung.max(Rung::Read)).min(rung), role)
    }

    pub fn allowed(&self, c: &Change) -> bool {
        if c.stamp.peer != peer_of(&c.device, &self.id) || !self.access.holds(&c.author, &c.device) {
            return false;
        }
        let base = self.base(&c.author, c.position);
        if base < Rung::Read {
            return false;
        }
        let (rung, role) = self.rung_of(&c.author, c.position);
        let may = |need: Rung, limit: Option<Limit>| rung >= need && limit.is_none_or(|l| !role.forbids(l));
        let guest = self.access.kind(&c.author) == Kind::Guest;
        match c.key.entity {
            // a device's word about its own changes, and no other's
            Entity::Team if c.key.field.starts_with(SENT) => {
                !guest && may(Rung::Write, None) && c.key.field == sent_field(c.stamp.peer) && c.value.as_u64().is_some_and(|upto| upto < c.stamp.lamport)
            }
            // said once, by the account the team's id is made from
            Entity::Team if c.key.field == "founder" => {
                !guest && base >= Rung::Write && c.value.as_str().is_some_and(|nonce| crate::rules::team_id(&c.author, nonce) == self.id)
            }
            // anyone who writes issues names what they are about
            Entity::Label => !guest && may(Rung::Write, None),
            Entity::Team | Entity::Status | Entity::Role | Entity::Person => !guest && base >= Rung::Manage,
            // a template's fields are what its author may set: its status
            // closes nothing their role may not close
            // only its author, or someone with Manage, writes a template: its
            // id is made from its author's account and a nonce it carries
            Entity::Template => {
                let closing = c.value.get("status").and_then(|s| s.as_str()).and_then(|s| self.status_kind(s)).is_some_and(|k| k.closed());
                let owner = match (c.value.get("author").and_then(|a| a.as_str()), c.value.get("nonce").and_then(|n| n.as_str())) {
                    (Some(a), Some(n)) if crate::rules::template_id(a, n) == c.key.id => a,
                    _ => return false,
                };
                !guest && may(Rung::Write, None) && (owner == c.author || base >= Rung::Manage) && !(closing && role.forbids(Limit::Complete))
            }
            Entity::Field => !guest && base >= Rung::Manage,
            Entity::Time => !guest && may(Rung::Write, Some(Limit::LogTime)) && self.time_allowed(c, &role),
            // the money store's own access says who holds the grant
            Entity::Rate | Entity::Budget => !guest && base >= Rung::Manage,
            Entity::Cost => {
                if guest || rung < Rung::Write {
                    return false;
                }
                match c.key.field.as_str() {
                    "created" => c.value.get("nonce").and_then(|n| n.as_str()).is_some_and(|n| cost_id(&c.author, n) == c.key.id),
                    _ => self.reg(&Key::new(Entity::Cost, &c.key.id, "created")).is_some_and(|r| r.author == c.author) || base >= Rung::Manage,
                }
            }
            Entity::View => !guest && may(Rung::Write, Some(Limit::ManageViews)),
            Entity::Cycle => !guest && may(Rung::Write, Some(Limit::EditCycles)),
            Entity::Project | Entity::Milestone => !guest && may(Rung::Write, Some(Limit::EditProjects)),
            // a reaction, as on a comment
            Entity::Update if c.key.field.starts_with(crate::rules::REACT) => {
                rung >= Rung::Comment && c.key.field[crate::rules::REACT.len()..] == c.author
            }
            Entity::Update => {
                let theirs = || self.poster(&c.key.id).as_deref() == Some(&c.author);
                !guest && may(Rung::Write, None) && match c.key.field.as_str() {
                    "update" | "edited" => theirs(),
                    "deleted" => theirs() || rung >= Rung::Manage,
                    _ => true,
                }
            }
            Entity::Relation => !guest && may(Rung::Write, None),
            // a link's rung follows its ends: Manage for a team's or
            // project's repository, Write for the rest
            Entity::Link => {
                let ends = if c.key.field == "link" { Some(&c.value) } else { self.reg(&Key::new(Entity::Link, &c.key.id, "link")).map(|r| &r.value) };
                match ends.and_then(|v| crate::links::parse(&c.key.id, v)) {
                    Some((from, to)) => !guest && matches!(c.key.field.as_str(), "link" | "removed" | "closes") && may(crate::links::needs(&from, &to), None),
                    // a kind or removal before its ends are known
                    None => c.key.field != "link" && !guest && may(Rung::Manage, None),
                }
            }
            Entity::Comment => {
                if rung < Rung::Comment {
                    return false;
                }
                let creator = self.reg(&Key::new(Entity::Comment, &c.key.id, "created")).map(|r| r.author.as_str());
                match c.key.field.as_str() {
                    // a comment's id is made from its author: nobody else's
                    // create counts for it
                    "created" => c.value.get("nonce").and_then(|n| n.as_str()).is_some_and(|n| crate::rules::comment_id(&c.author, n) == c.key.id),
                    "deleted" => creator == Some(&c.author) || rung >= Rung::Manage,
                    // whoever may answer a thread may settle it, or open it again
                    "resolved" => creator.is_some() && (c.value.is_boolean() || c.value.is_null()),
                    // a reaction is its own account's, by a device of it (above)
                    f if f.starts_with(crate::rules::REACT) => f[crate::rules::REACT.len()..] == c.author,
                    _ => creator == Some(&c.author),
                }
            }
            Entity::Issue => self.issue_allowed(c, rung, &role, guest),
        }
    }

    /// Who posted an update: the account its id is made from, or of one from an
    /// app before `update_id` whoever wrote it first
    fn poster(&self, id: &str) -> Option<String> {
        let all = self.log.changes();
        let posts = self.by_entity.get(&(Entity::Update, id.to_string()))?.iter().map(|&i| &all[i]).filter(|c| {
            c.key.field == "update" && c.stamp.peer == peer_of(&c.device, &self.id) && self.access.holds(&c.author, &c.device)
                && self.access.kind(&c.author) != Kind::Guest && self.rung_of(&c.author, c.position).0 >= Rung::Write
        });
        let made = |c: &Change| c.value.get("nonce").and_then(|n| n.as_str()).is_some_and(|n| crate::rules::update_id(&c.author, n) == id);
        posts.min_by_key(|c| (!made(c), c.stamp)).map(|c| c.author.clone())
    }

    fn issue_allowed(&self, c: &Change, rung: Rung, role: &Role, guest: bool) -> bool {
        let created = self.reg(&Key::new(Entity::Issue, &c.key.id, "created"));
        let own = self.creator(&c.key.id).is_some_and(|(a, _)| a == c.author);
        let may = |limit: Option<Limit>| rung >= Rung::Write && !guest && limit.is_none_or(|l| !role.forbids(l));
        let others = if own { None } else { Some(Limit::EditOthers) };
        let field = c.key.field.as_str();
        match field {
            // an issue's id is made from its creator (or, for a recurring
            // issue, its template and day): nobody else's create counts
            "created" => match self.create_kind(&c.key.id, &c.author, c.position, c.at, &c.value) {
                Some(Create::Own) => may(None) || (rung >= Rung::Comment && self.settings().guest_issues),
                Some(Create::Occurrence { .. }) => rung >= Rung::Write && !guest,
                None => false,
            },
            // a guest's own words, and nothing else of the issue
            "title" | "description" => may(others) || (own && rung >= Rung::Comment),
            // a number from the writing device's own block, by a device of the
            // account whose device made the issue: another of its devices gives
            // a new one where the first never comes back to
            // A guest's device knows only its project's numbers: whoever may
            // write gives its issues theirs
            "number" => created.is_some_and(|r| r.author == c.author || (may(None) && self.access.kind(&r.author) == Kind::Guest)),
            "status" => {
                let closing = crate::links::status_of(&c.value).and_then(|s| self.status_kind(s)).is_some_and(|k| k.closed());
                // a change citing Git: only as Git's signed records say,
                // where this device can read them (P9)
                let cited = c.value.get("cite").is_none_or(|_| crate::links::cite_of(&c.value).is_some_and(|ci| crate::links::cite_holds(self.git.as_ref(), &ci)));
                may(others) && (!closing || !role.forbids(Limit::Complete)) && cited
            }
            "deleted" => may(Some(Limit::DeleteIssues)) && (own || !role.forbids(Limit::EditOthers)),
            "accepted" | "declineReason" | "snoozed" => may(Some(Limit::Triage)),
            "archived" => may(None),
            "start" | "finish" | "duration" | "notBefore" | "mode" => may(Some(Limit::EditSchedule)),
            f if f.starts_with("dismiss:") => may(Some(Limit::EditSchedule)),
            // a custom value counts only when it fits its field
            f if f.starts_with("custom:") => may(others) && self.custom_fits(&f[7..], &c.value),
            _ => may(others),
        }
    }

    /// The one check of a create, for judging it and for reading who made
    /// the issue: a nonce (a string, with no template or day beside it) that
    /// makes this id from the writer's account, or a recurring issue
    fn create_kind(&self, id: &str, author: &str, position: u64, at: i64, v: &Value) -> Option<Create> {
        let o = v.as_object()?;
        let occurrence = o.contains_key("template") || o.contains_key("day") || o.contains_key("version");
        match (o.get("nonce"), occurrence) {
            (Some(Value::String(n)), false) => (crate::rules::issue_id(author, n) == id).then_some(Create::Own),
            (None, true) => self.occurrence(id, position, at, v).map(|(author, position)| Create::Occurrence { author, position }),
            _ => None,
        }
    }

    /// A recurring issue's author: its create names a template version (the
    /// template register's write, by stamp) that counted, a day that version
    /// comes on and that is not after the create, an id made from the two,
    /// and a copy of that version's fields. Its author must be allowed to
    /// make issues at the create's access position: a device running the
    /// rule lends it no authority of its own, and a later edit of the
    /// template changes neither its author nor its fields
    fn occurrence(&self, id: &str, position: u64, at: i64, v: &Value) -> Option<(String, u64)> {
        let tpl_id = v.get("template")?.as_str()?;
        let day = crate::date::Date::parse(v.get("day")?.as_str()?)?;
        if crate::rules::occurrence_id(tpl_id, day) != id {
            return None;
        }
        let stamp: Stamp = serde_json::from_value(v.get("version")?.clone()).ok()?;
        let ch = self.log.find(stamp)?;
        if ch.key != Key::new(Entity::Template, tpl_id, "template") || !self.allowed(ch) {
            return None;
        }
        let t: Template = serde_json::from_value(ch.value.clone()).ok()?;
        if day > crate::date::Date::from_unix(at) || !crate::rules::on_schedule(&t, day) {
            return None;
        }
        let copy = crate::rules::occurrence_copy(&t);
        if ["title", "status", "assignee", "labels"].iter().any(|f| v.get(*f) != copy.get(*f)) {
            return None;
        }
        let (rung, _) = self.rung_of(&t.author, position);
        (rung >= Rung::Write && self.access.kind(&t.author) != Kind::Guest).then_some((t.author, position))
    }

    /// Who made an issue, and at what access position
    pub fn creator(&self, id: &str) -> Option<(String, u64)> {
        let r = self.reg(&Key::new(Entity::Issue, id, "created"))?;
        match self.create_kind(id, &r.author, r.position, r.at, &r.value)? {
            Create::Own => Some((r.author.clone(), r.position)),
            Create::Occurrence { author, position } => Some((author, position)),
        }
    }

    // ---- reading issues ----

    fn materialize(&mut self, id: &str) {
        if let Some(old) = self.issues.remove(id) {
            if let Some(n) = old.number {
                if let Some(s) = self.numbers.get_mut(&n) {
                    s.remove(id);
                }
            }
        }
        let Some(issue) = self.read_issue(id) else {
            return;
        };
        if let Some(n) = issue.number {
            self.numbers.entry(n).or_default().insert(id.to_string());
        }
        self.issues.insert(id.to_string(), issue);
    }

    fn read_issue(&self, id: &str) -> Option<Issue> {
        let created = self.reg(&Key::new(Entity::Issue, id, "created"))?.clone();
        let (creator, creator_at) = self.creator(id)?;
        let mut i = Issue {
            id: id.into(),
            number: None,
            clash: false,
            was: vec![],
            title: String::new(),
            description: String::new(),
            status: String::new(),
            assignee: None,
            priority: Priority(0),
            labels: vec![],
            estimate: None,
            parent: None,
            project: None,
            milestone: None,
            cycle: None,
            due: None,
            order: String::new(),
            custom: BTreeMap::new(),
            from_triage: self.access.rung(&creator, creator_at) < Rung::Write || self.access.kind(&creator) == Kind::Guest,
            creator,
            created: created.at,
            closed: None,
            accepted: false,
            snoozed: None,
            archived: None,
            deleted: false,
            moved: None,
            decline_reason: None,
            template: None,
            updated: created.at,
        };
        // a recurring issue starts from the copy of its template version
        // its create holds (checked in `occurrence`), never the live template
        if let Some(t) = created.value.get("template").and_then(|t| t.as_str()) {
            let v = &created.value;
            i.template = Some(t.to_string());
            i.title = v.get("title").and_then(|x| x.as_str()).unwrap_or("").into();
            i.status = v.get("status").and_then(|x| x.as_str()).unwrap_or("").into();
            i.assignee = v.get("assignee").and_then(|x| x.as_str()).map(|x| x.to_string());
            i.labels = v.get("labels").and_then(|x| x.as_array()).into_iter().flatten().filter_map(|x| x.as_str().map(|x| x.to_string())).collect();
            i.due = v.get("day").and_then(|d| d.as_str()).and_then(crate::date::Date::parse);
        }
        let s = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(|s| s.to_string());
        // the project a guest makes it in: a guest writes no other field that says so
        i.project = created.value.get("project").and_then(s);
        let (mut status_at, mut archived_at) = (0, 0);
        for (f, r) in self.fields(Entity::Issue, id) {
            i.updated = i.updated.max(r.at);
            let v = &r.value;
            match f {
                "title" => i.title = v.as_str().unwrap_or("").into(),
                "description" => i.description = v.as_str().unwrap_or("").into(),
                "status" => {
                    i.status = crate::links::status_of(v).unwrap_or("").into();
                    status_at = r.at;
                }
                "assignee" => i.assignee = s(v),
                "priority" => i.priority = Priority(v.as_u64().unwrap_or(0).min(4) as u8),
                "estimate" => i.estimate = v.as_u64().map(|n| n.min(10_000) as u32),
                "project" => i.project = s(v),
                "milestone" => i.milestone = s(v),
                "cycle" => i.cycle = s(v),
                "due" => i.due = v.as_str().and_then(crate::date::Date::parse),
                "order" => i.order = v.as_str().filter(|k| crate::order::valid(k)).unwrap_or("").into(),
                "accepted" => i.accepted = v.as_bool().unwrap_or(false),
                "snoozed" => i.snoozed = v.as_str().and_then(crate::date::Date::parse),
                "archived" => {
                    i.archived = s(v);
                    archived_at = r.at;
                }
                "deleted" => i.deleted = v.as_bool().unwrap_or(false),
                "moved" => i.moved = v.get("team").and_then(s).zip(v.get("issue").and_then(s)),
                "declineReason" => i.decline_reason = s(v),
                "number" => i.number = self.number_of(v, &r.device),
                _ => {
                    if let Some(l) = f.strip_prefix("label:") {
                        i.labels.retain(|x| x != l);
                        if v.as_bool() == Some(true) {
                            i.labels.push(l.to_string());
                        }
                    } else if let Some(cf) = f.strip_prefix("custom:") {
                        if !v.is_null() && self.custom_fits(cf, v) {
                            i.custom.insert(cf.to_string(), v.clone());
                        }
                    }
                }
            }
        }
        for (_, n, _) in self.given.get(id).into_iter().flatten() {
            if Some(*n) != i.number && !i.was.contains(n) {
                i.was.push(*n);
            }
        }
        // labels the team no longer has are left out
        let defined: HashSet<String> = self.ids(Entity::Label).into_iter().filter(|l| self.val(Entity::Label, l, "deleted").and_then(|v| v.as_bool()) != Some(true)).collect();
        i.labels.retain(|l| defined.contains(l));
        if self.status_kind(&i.status).is_none() {
            i.status = self.statuses().into_iter().find(|s| s.kind == StatusKind::Backlog || s.kind == StatusKind::Unstarted).map(|s| s.id).unwrap_or_default();
        } else if self.status_gone(&i.status) {
            // one the team took away: under the first of its kind
            let (all, kind) = (self.statuses(), self.status_kind(&i.status));
            if let Some(to) = all.iter().find(|s| s.id == i.status).or_else(|| all.iter().find(|s| Some(s.kind) == kind)) {
                i.status = to.id.clone();
            }
        }
        // P2b: an issue from someone without Write shows at triage, with
        // nobody on it, until someone with Write accepts it
        if i.from_triage && !i.accepted {
            if let Some(t) = self.triage_status() {
                i.status = t;
            }
            i.assignee = None;
        }
        if self.status_kind(&i.status).is_some_and(|k| k.closed()) {
            i.closed = Some(status_at.max(i.created));
        }
        // the mark says it was closed then: one opened since is out again
        if i.closed.is_none() || archived_at < status_at {
            i.archived = None;
        }
        Some(i)
    }

    fn number_of(&self, v: &Value, device: &str) -> Option<u64> {
        let n = v.get("n")?.as_u64()?;
        let block: crate::numbers::Block = serde_json::from_value(v.get("block")?.clone()).ok()?;
        (block.team == self.id && block.device == device && block.first <= n && n <= block.last && self.blocks.valid(&block)).then_some(n)
    }

    /// The comments that came with a moved issue: (the issue, what the comment
    /// was) -> what it is
    pub(crate) fn carried(&self) -> HashMap<(String, String), String> {
        let of = |id: &String| {
            let v = self.val(Entity::Comment, id, "created")?;
            Some((v.get("issue")?.as_str()?.to_string(), v.get("from")?.as_str()?.to_string()))
        };
        self.ids(Entity::Comment).into_iter().filter_map(|id| Some((of(&id)?, id))).collect()
    }

    /// The team whose others' words a change holds, that whoever moved an
    /// issue signed again
    pub fn others_of(&self, k: &Key) -> Option<&str> {
        let of = |issue: &str| self.val(Entity::Issue, issue, "created")?.get("from")?.get("words")?.as_str();
        match k.entity {
            Entity::Issue => of(&k.id),
            Entity::Link => match serde_json::from_value(self.val(Entity::Link, &k.id, "link")?.get("from")?.clone()).ok()? {
                crate::links::From::Issue(i) => of(&i),
                _ => None,
            },
            Entity::Comment => self.val(Entity::Comment, &k.id, "created")?.get("copied")?.get("team")?.as_str(),
            _ => None,
        }
    }

    /// The issues that moved to another team
    pub fn moved(&self) -> impl Iterator<Item = &str> {
        self.issues.values().filter(|i| i.moved.is_some() && !i.deleted).map(|i| i.id.as_str())
    }

    /// Every issue the team holds that is not deleted, archived ones
    /// included, with clashes marked
    pub fn issues(&self) -> Vec<Issue> {
        self.issues.values().filter(|i| !i.deleted).map(|i| self.with_parent(i)).collect()
    }

    /// Those deleted, which can be brought back
    pub fn deleted_issues(&self) -> Vec<Issue> {
        self.issues.values().filter(|i| i.deleted).map(|i| self.with_parent(i)).collect()
    }

    pub fn issue(&self, id: &str) -> Option<Issue> {
        self.issues.get(id).map(|i| self.with_parent(i))
    }

    /// The highest manual order key any issue holds
    pub fn last_order(&self) -> Option<String> {
        self.issues.values().map(|i| i.order.as_str()).filter(|o| !o.is_empty()).max().map(|o| o.to_string())
    }

    pub fn issue_count(&self) -> usize {
        self.issues.len()
    }

    fn with_parent(&self, i: &Issue) -> Issue {
        let tree = self.tree();
        let mut i = i.clone();
        i.clash = i.number.is_some_and(|n| self.numbers.get(&n).is_some_and(|s| s.len() > 1));
        i.parent = tree.get(&i.id).cloned();
        // a deleted project's issues are in none; brought back, it has them again
        i.project = i.project.take().filter(|p| self.val(Entity::Project, p, "deleted").and_then(|v| v.as_bool()) != Some(true));
        // a milestone is its project's: none once it is deleted or the issue
        // is in another project. Read here, as the milestone may change or
        // come after the issue
        i.milestone = i.milestone.take().filter(|m| {
            let is = |f| self.val(Entity::Milestone, m, f);
            is("project").and_then(|v| v.as_str()) == i.project.as_deref() && is("deleted").and_then(|v| v.as_bool()) != Some(true)
        });
        i
    }

    /// The sub-issue tree: moves taken in stamp order, a move that would
    /// put an issue under itself left out, the same on every device
    pub fn parent_of(&self, id: &str) -> Option<String> {
        self.tree().get(id).cloned()
    }

    pub fn tree(&self) -> Arc<HashMap<String, String>> {
        if let Some(p) = self.parents.borrow().as_ref() {
            return p.clone();
        }
        let t = Arc::new(self.compute_tree());
        self.parents.replace(Some(t.clone()));
        t
    }

    fn compute_tree(&self) -> HashMap<String, String> {
        let mut moves: Vec<(Stamp, &str, Option<&str>)> = self
            .regs
            .iter()
            .filter(|(k, _)| k.entity == Entity::Issue && k.field == "parent")
            .map(|(k, r)| (r.stamp, k.id.as_str(), r.value.as_str().filter(|s| !s.is_empty())))
            .collect();
        moves.sort();
        let mut eff: HashMap<String, String> = HashMap::new();
        for (_, child, parent) in moves {
            match parent {
                None => {
                    eff.remove(child);
                }
                Some(p) => {
                    if !self.issues.get(p).is_some_and(|i| !i.deleted) {
                        continue;
                    }
                    // p must not be child or under it
                    let mut at = Some(p.to_string());
                    let mut looped = false;
                    let mut steps = 0;
                    while let Some(x) = at {
                        if x == child || steps > eff.len() {
                            looped = true;
                            break;
                        }
                        at = eff.get(&x).cloned();
                        steps += 1;
                    }
                    if !looped {
                        eff.insert(child.to_string(), p.to_string());
                    }
                }
            }
        }
        eff
    }

    pub fn number_taken(&self, n: u64) -> bool {
        self.numbers.get(&n).is_some_and(|s| !s.is_empty())
    }

    /// An issue's activity, oldest first: who changed what from what to
    /// what, at times held to the reader's clock plus five minutes and never
    /// before the change before them (P15)
    pub fn activity(&self, id: &str) -> Vec<Activity> {
        let Some(idx) = self.by_entity.get(&(Entity::Issue, id.to_string())) else {
            return vec![];
        };
        let all = self.log.changes();
        let mut cs: Vec<(usize, &Change)> = idx.iter().map(|&i| (i, &all[i])).filter(|(_, c)| self.allowed(c)).collect();
        cs.sort_by_key(|(_, c)| standing(c.stamp, c.at));
        let mut last: HashMap<&str, Value> = HashMap::new();
        let mut prev_t = i64::MIN;
        let mut out = Vec::new();
        for (i, c) in cs {
            let recv = self.received.get(i).copied().unwrap_or(c.at);
            let t = c.at.min(recv + SKEW).max(prev_t);
            prev_t = t;
            let from = last.insert(c.key.field.as_str(), c.value.clone()).unwrap_or(Value::Null);
            out.push(Activity { who: c.author.clone(), field: c.key.field.clone(), from, to: c.value.clone(), at: t });
        }
        out
    }

    // ---- other records ----

    pub fn labels(&self) -> Vec<Label> {
        let mut out: Vec<Label> = self
            .ids(Entity::Label)
            .into_iter()
            .filter(|id| self.val(Entity::Label, id, "deleted").and_then(|v| v.as_bool()) != Some(true))
            .map(|id| Label { name: self.text(Entity::Label, &id, "name"), color: self.text(Entity::Label, &id, "color"), id })
            .collect();
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
        out
    }

    pub fn relations(&self) -> Vec<Relation> {
        self.ids(Entity::Relation)
            .into_iter()
            .filter(|id| self.val(Entity::Relation, id, "removed").and_then(|v| v.as_bool()) != Some(true))
            .filter_map(|id| {
                let v = self.val(Entity::Relation, &id, "relation")?;
                let mut r: Relation = serde_json::from_value(v.clone()).ok()?;
                r.id = id;
                (r.from != r.to).then_some(r)
            })
            .collect()
    }

    // a register each, as members are: two added at once both stay. An
    // address that is no web page never reaches the window
    fn resources(&self, project: &str) -> Vec<crate::model::Resource> {
        let mut all: Vec<crate::model::Resource> = self
            .fields(Entity::Project, project)
            .filter_map(|(f, r)| {
                let id = f.strip_prefix("resource:")?;
                let x: crate::model::Resource = serde_json::from_value(r.value.clone()).ok()?;
                crate::fields::link_ok(&x.url).then(|| crate::model::Resource { id: id.into(), ..x })
            })
            .collect();
        all.sort_by(|a, b| a.at.cmp(&b.at).then(a.id.cmp(&b.id)));
        all
    }

    pub fn projects(&self) -> Vec<Project> {
        let mut out: Vec<Project> = self
            .ids(Entity::Project)
            .into_iter()
            .filter(|id| self.val(Entity::Project, id, "deleted").and_then(|v| v.as_bool()) != Some(true))
            .filter(|id| self.val(Entity::Project, id, "name").is_some())
            .map(|id| Project {
                name: self.text(Entity::Project, &id, "name"),
                icon: self.text(Entity::Project, &id, "icon"),
                lead: Some(self.text(Entity::Project, &id, "lead")).filter(|s| !s.is_empty()),
                members: {
                    let mut m: Vec<String> = self.fields(Entity::Project, &id).filter_map(|(f, r)| f.strip_prefix("member:").filter(|_| r.value.as_bool() == Some(true)).map(|a| a.to_string())).collect();
                    m.sort();
                    m
                },
                state: self.val(Entity::Project, &id, "state").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default(),
                start: self.val(Entity::Project, &id, "start").and_then(|v| v.as_str()).and_then(crate::date::Date::parse),
                target: self.val(Entity::Project, &id, "target").and_then(|v| v.as_str()).and_then(crate::date::Date::parse),
                description: self.text(Entity::Project, &id, "description"),
                summary: self.text(Entity::Project, &id, "summary"),
                resources: self.resources(&id),
                order: self.text(Entity::Project, &id, "order"),
                initiative: Some(self.text(Entity::Project, &id, "initiative")).filter(|s| !s.is_empty()),
                id,
            })
            .collect();
        out.sort_by(|a, b| a.order.cmp(&b.order).then(a.name.cmp(&b.name)).then(a.id.cmp(&b.id)));
        out
    }

    pub fn milestones(&self) -> Vec<Milestone> {
        let mut out: Vec<Milestone> = self
            .ids(Entity::Milestone)
            .into_iter()
            .filter(|id| self.val(Entity::Milestone, id, "deleted").and_then(|v| v.as_bool()) != Some(true))
            .filter_map(|id| {
                Some(Milestone {
                    project: self.val(Entity::Milestone, &id, "project")?.as_str()?.to_string(),
                    name: self.text(Entity::Milestone, &id, "name"),
                    date: self.val(Entity::Milestone, &id, "date").and_then(|v| v.as_str()).and_then(crate::date::Date::parse),
                    id,
                })
            })
            .collect();
        out.sort_by(|a, b| a.date.cmp(&b.date).then(a.name.cmp(&b.name)));
        out
    }

    fn gone(&self, entity: Entity, id: &str) -> bool {
        self.val(entity, id, "deleted").and_then(|v| v.as_bool()) == Some(true)
    }

    /// The project an update is of, unless it was deleted
    pub fn update_of(&self, id: &str) -> Option<&str> {
        self.val(Entity::Update, id, "update").filter(|_| !self.gone(Entity::Update, id))?.get("project")?.as_str()
    }

    pub fn updates(&self, project: &str) -> Vec<Update> {
        let mut out: Vec<Update> = self
            .ids(Entity::Update)
            .into_iter()
            .filter(|id| !self.gone(Entity::Update, id))
            .filter_map(|id| {
                let r = self.reg(&Key::new(Entity::Update, &id, "update"))?;
                let again = self.val(Entity::Update, &id, "edited");
                let v = again.unwrap_or(&r.value);
                (r.value.get("project")?.as_str()? == project).then(|| Update {
                    project: project.into(),
                    health: v.get("health").and_then(|h| serde_json::from_value(h.clone()).ok()).unwrap_or(Health::OnTrack),
                    text: v.get("text").and_then(|t| t.as_str()).unwrap_or("").into(),
                    by: r.author.clone(),
                    at: r.at,
                    edited: again.is_some(),
                    reactions: self.reactions(Entity::Update, &id),
                    id,
                })
            })
            .collect();
        out.sort_by(|a, b| b.at.cmp(&a.at).then(b.id.cmp(&a.id)));
        out
    }

    pub fn cycles(&self) -> Vec<Cycle> {
        let mut out: Vec<Cycle> = self
            .ids(Entity::Cycle)
            .into_iter()
            .filter_map(|id| {
                let v = self.val(Entity::Cycle, &id, "cycle")?;
                let mut c: Cycle = serde_json::from_value(v.clone()).ok()?;
                c.id = id;
                (c.end >= c.start).then_some(c)
            })
            .collect();
        out.sort_by_key(|c| (c.start, c.number));
        out
    }

    fn reactions(&self, on: Entity, id: &str) -> Vec<(String, Vec<String>)> {
        let mut out: Vec<(String, Vec<String>)> = vec![];
        for (field, r) in self.fields(on, id) {
            let Some(who) = field.strip_prefix(crate::rules::REACT) else { continue };
            for e in crate::rules::emojis(&r.value) {
                match out.iter_mut().find(|(o, _)| *o == e) {
                    Some((_, all)) => all.push(who.into()),
                    None => out.push((e, vec![who.into()])),
                }
            }
        }
        // each in its place, whoever comes and goes
        out.sort();
        out
    }

    /// What someone given one project and nothing else of the team reads: as
    /// each field stands now, the project's own, its milestones, updates and
    /// issues, the comments on both, with the statuses, the labels they use and
    /// the team's name. `given`: what they have already; an
    /// issue, a comment or an update that is gone from the project says so, and nothing more
    pub fn copy_of(&self, project: &str, given: &HashSet<String>) -> Vec<Change> {
        let here: HashSet<&str> = self.issues.values().filter(|i| i.project.as_deref() == Some(project) && !i.deleted).map(|i| i.id.as_str()).collect();
        let labels: HashSet<&str> = self.issues.values().filter(|i| here.contains(i.id.as_str())).flat_map(|i| i.labels.iter().map(String::as_str)).collect();
        let milestones: HashSet<String> = self.milestones().into_iter().filter(|m| m.project == project).map(|m| m.id).collect();
        let updates: HashSet<String> = self.updates(project).into_iter().map(|u| u.id).collect();
        // a recurring issue is judged by the version of its template it was made of
        let version = |i: &&str| self.val(Entity::Issue, i, "created").and_then(|v| serde_json::from_value::<Stamp>(v.get("version")?.clone()).ok());
        let versions: HashSet<Stamp> = here.iter().filter_map(version).collect();
        let mut out = vec![];
        for c in self.log.changes() {
            if c.key.entity == Entity::Template && versions.contains(&c.stamp) {
                out.push(c.clone());
                continue;
            }
            let (id, field) = (c.key.id.as_str(), c.key.field.as_str());
            if self.reg(&c.key).is_none_or(|r| r.stamp != c.stamp) {
                continue;
            }
            let mut c = c.clone();
            let shown = match c.key.entity {
                Entity::Team => matches!(field, "name" | "prefix" | "founder" | "estimates" | "guestIssues"),
                Entity::Status => true,
                Entity::Label => labels.contains(id),
                Entity::Project => id == project,
                Entity::Milestone => milestones.contains(id),
                Entity::Update => {
                    if field == "update" && self.val(Entity::Update, id, "edited").is_some() {
                        c.value["text"] = Value::String(String::new());
                    }
                    updates.contains(id) || field == "deleted" && given.contains(id)
                }
                Entity::Issue if here.contains(id) => match field {
                    // where it was, or went, is not of the project
                    "created" => {
                        c.value.as_object_mut().map(|v| v.remove("from"));
                        true
                    }
                    "cycle" | "moved" => false,
                    "parent" => c.value.as_str().is_none_or(|p| p.is_empty() || here.contains(p)),
                    f => !f.starts_with("custom:") && !f.starts_with("dismiss:"),
                },
                Entity::Issue => given.contains(id) && matches!(field, "project" | "deleted"),
                Entity::Comment => {
                    let deleted = self.gone(Entity::Comment, id);
                    let about = |k: &str| self.val(Entity::Comment, id, "created").and_then(|v| v.get(k)?.as_str());
                    let read = about("issue").is_some_and(|i| here.contains(i)) || about("update").is_some_and(|u| updates.contains(u));
                    // what was written first is not said of one written again
                    if field == "created" && self.reg(&Key::new(Entity::Comment, id, "text")).is_some() {
                        c.value["text"] = Value::String(String::new());
                    }
                    if deleted { field == "deleted" && given.contains(id) } else { read }
                }
                _ => false,
            };
            if shown {
                out.push(c);
            }
        }
        out
    }

    pub fn comments(&self, issue: &str) -> Vec<Comment> {
        self.said_of("issue", issue)
    }

    /// The answers to a project update, first to last: comments that name it
    /// where others name an issue
    pub fn answers(&self, update: &str) -> Vec<Comment> {
        self.said_of("update", update)
    }

    fn said_of(&self, what: &str, about: &str) -> Vec<Comment> {
        let mut out: Vec<Comment> = self
            .ids(Entity::Comment)
            .into_iter()
            .filter_map(|id| {
                let created = self.reg(&Key::new(Entity::Comment, &id, "created"))?;
                if created.value.get(what)?.as_str()? != about {
                    return None;
                }
                let text = self.reg(&Key::new(Entity::Comment, &id, "text"));
                let words = text.and_then(|t| t.value.as_str()).or_else(|| created.value.get("text").and_then(|t| t.as_str())).unwrap_or("");
                // one changed since is the copier's own, and says what it says
                let copied = created.value.get("copied").and_then(|c| serde_json::from_value::<crate::model::Copied>(c.clone()).ok());
                let whose = copied.filter(|c| text.is_none() && c.words(words).is_some());
                Some(Comment {
                    issue: about.into(),
                    text: whose.as_ref().and_then(|c| c.words(words)).unwrap_or(words).into(),
                    copied: whose,
                    by: created.author.clone(),
                    at: created.at,
                    edited: text.is_some(),
                    deleted: self.gone(Entity::Comment, &id),
                    to: created.value.get("to").and_then(|t| t.as_str()).map(String::from),
                    reactions: self.reactions(Entity::Comment, &id),
                    resolved: self.reg(&Key::new(Entity::Comment, &id, "resolved")).filter(|r| r.value == true).map(|r| r.author.clone()),
                    id,
                })
            })
            .collect();
        out.sort_by(|a, b| a.at.cmp(&b.at).then(a.id.cmp(&b.id)));
        // an answer stands under the one that began the thread; one to a
        // comment that is not here, or round in a ring, by itself (written, it
        // names the first already)
        let to: HashMap<String, Option<String>> = out.iter().map(|c| (c.id.clone(), c.to.clone())).collect();
        for c in &mut out {
            let mut at = c.to.take();
            for _ in 0..8 {
                match at.as_ref().map(|a| to.get(a)) {
                    Some(Some(Some(up))) => at = Some(up.clone()),
                    Some(Some(None)) => {
                        c.to = at;
                        break;
                    }
                    _ => break,
                }
            }
        }
        out
    }

    pub fn views(&self) -> Vec<View> {
        self.ids(Entity::View)
            .into_iter()
            .filter(|id| self.val(Entity::View, id, "deleted").and_then(|v| v.as_bool()) != Some(true))
            .filter_map(|id| {
                let mut v: View = serde_json::from_value(self.val(Entity::View, &id, "view")?.clone()).ok()?;
                v.id = id;
                Some(v)
            })
            .collect()
    }

    pub fn initiatives(&self) -> Vec<Initiative> {
        self.ids(Entity::View)
            .into_iter()
            .filter(|id| self.val(Entity::View, id, "deleted").and_then(|v| v.as_bool()) != Some(true))
            .filter_map(|id| {
                let i: Initiative = serde_json::from_value(self.val(Entity::View, &id, "initiative")?.clone()).ok()?;
                Some(Initiative { id, ..i })
            })
            .collect()
    }

    /// What new projects can start from, by name
    pub fn project_templates(&self) -> Vec<ProjectTemplate> {
        let mut out: Vec<ProjectTemplate> = self
            .ids(Entity::View)
            .into_iter()
            .filter(|id| !self.gone(Entity::View, id))
            .filter_map(|id| {
                let t: ProjectTemplate = serde_json::from_value(self.val(Entity::View, &id, "project")?.clone()).ok()?;
                Some(ProjectTemplate { id, ..t })
            })
            .collect();
        out.sort_by(|a, b| (a.name.to_lowercase(), &a.id).cmp(&(b.name.to_lowercase(), &b.id)));
        out
    }

    /// What new issues can start from, by name
    pub fn issue_templates(&self) -> Vec<IssueTemplate> {
        let mut out: Vec<IssueTemplate> = self
            .ids(Entity::View)
            .into_iter()
            .filter(|id| self.val(Entity::View, id, "deleted").and_then(|v| v.as_bool()) != Some(true))
            .filter_map(|id| {
                let t: IssueTemplate = serde_json::from_value(self.val(Entity::View, &id, "issue")?.clone()).ok()?;
                Some(IssueTemplate { id, ..t })
            })
            .collect();
        out.sort_by(|a, b| (a.name.to_lowercase(), &a.id).cmp(&(b.name.to_lowercase(), &b.id)));
        out
    }

    pub fn templates(&self) -> Vec<Template> {
        self.ids(Entity::Template)
            .into_iter()
            .filter_map(|id| {
                let mut t: Template = serde_json::from_value(self.val(Entity::Template, &id, "template")?.clone()).ok()?;
                t.id = id;
                Some(t)
            })
            .collect()
    }
}
