// Access records (docs/design/accounts.md, The access record): each
// organisation's, and each person's who shares, an append-only chain of signed
// changes kept beside the names log. The Worker orders them and applies
// `accounts-core`'s `access::act`; every device and box replays the chain with
// `check_chain`, against the names log as it stood when each change came in,
// so the Worker can refuse or hold back a change, never make one.
//
// Each organisation and person has one record, its id made from whose it
// is; only the people it reaches now read it, a page at a time.

use crate::service::{Failure, Reply, State, Writes};
use crate::wire::{chain, hex32, Kind as LogKind, Malformed, Record};
use commonty_accounts_core::access::{
    self, act, belongs, new_access, Access, Grant, Kind, Op, Rung, Service, Where, Who,
};
use commonty_accounts_core::log::{self, Key, Kind as AccountKind};
use commonty_accounts_core::org::{Leaving, Removers, Role, Settings, StorageMode};
use commonty_accounts_core::signin;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const ACCESS_DOMAIN: &[u8] = b"commonty access v1\n";
pub const READ_DOMAIN: &[u8] = b"commonty access mine v1\n";
pub const PAGE_DOMAIN: &[u8] = b"commonty access read v1\n";
pub const RECORD_DOMAIN: &[u8] = b"commonty-access-record/v1\0";
// one change's text, at most: the longest op is a grant on one thing
pub const OP_MAX: usize = 1024;
// changes a record takes in all, take-backs aside: each take-back needs
// something before it to take back, so a record stays below twice this
pub const RECORD_CHANGES: u64 = 200_000;
// how far behind the log's end a change may be judged from where its
// signer stood: a Worker cannot place a change long before its signing
pub const NAMES_BEHIND: u64 = 16;
// changes one page of a record answers
pub const PAGE: u64 = 500;
// stored changes sort after everything the object loads at a cold start
pub const STORED: &str = "~a:";
// so do snapshots and who belongs to which record: a cold start loads only
// each record's index entry (`R:`), and a record's snapshot when a request
// needs it (`Book::ensure`, `Reply::need`), never all at once
pub const SNAPSHOT: &str = "~s:";
pub const INDEX: &str = "R:";
pub const MARK: &str = "~m:";
// snapshots held in memory at once, at most
pub const LOADED: usize = 256;
// the routes answer, and organisations are founded: on since the app opens
// organisations (2026-12-07, shared-content.md, Completion checks)
pub const ROUTES: bool = true;
// how far a change's own time may lag the Worker's; never ahead of it
pub const AT_SLACK: u64 = 300;
// changes one record takes in a day, take-backs aside (never refused), far
// above honest use
pub const DAY_CHANGES: usize = 10_000;
pub const DAY: u64 = 24 * 60 * 60;
// A record's snapshot is one stored value (Durable Object storage takes at
// most 2 MB in one): a change other than a take-back is refused when the
// snapshot after it, with room for a key set per grant, would not fit, so a
// take-back (which can give a thing its own key set) always does.
pub const SNAPSHOT_MAX: usize = 1_900_000;
pub const KEYSET_BYTES: usize = 160;

// the room a record's snapshot keeps for take-backs
pub fn snapshot_headroom(a: &Access) -> usize {
    (a.grants.len() + 3) * KEYSET_BYTES + 4096
}

// a take-back: never held up by any bound
pub fn takes_back(op: &Op) -> bool {
    matches!(op, Op::Ungrant(..) | Op::Remove(_) | Op::Leave | Op::Part(..) | Op::DropTeam(_))
}

// whether a record already took DAY_CHANGES changes, take-backs aside, in the
// day before `at` (by the changes' signed times)
pub fn day_full(changes: &[Stored], at: u64) -> bool {
    let recent: Vec<(u64, bool)> = changes
        .iter()
        .map(|s| (s.change.at, matches!(op_from(&s.change.op), Ok(Parsed::Op(op)) if takes_back(&op))))
        .collect();
    day_full_recent(&recent, at)
}

// the same over (time, take-back?) of the record's last changes, in order
pub fn day_full_recent(recent: &[(u64, bool)], at: u64) -> bool {
    let from = at.saturating_sub(DAY);
    recent.iter().rev().take_while(|(t, _)| *t >= from).filter(|(_, back)| !back).count() >= DAY_CHANGES
}

// the one record an organisation or a person has: its id comes from whose it
// is, so nobody can serve another for them
pub fn record_id(owner: &Key, whose: &Key) -> Key {
    let mut h = Sha256::new();
    h.update(RECORD_DOMAIN);
    h.update(owner);
    h.update(whose);
    h.finalize().into()
}

// the bytes a way signs to read a record from `from` on
pub fn page_bytes(owner: &Key, record: &Key, from: u64, account: &Key, by: &Key, at: u64) -> Vec<u8> {
    let mut b = Vec::with_capacity(PAGE_DOMAIN.len() + 32 * 4 + 16);
    b.extend_from_slice(PAGE_DOMAIN);
    b.extend_from_slice(owner);
    b.extend_from_slice(record);
    b.extend_from_slice(&from.to_be_bytes());
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&at.to_be_bytes());
    b
}

// one signed change, as sent
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Change {
    pub record: String,
    pub index: u64,
    pub account: String,
    pub by: String,
    // the change as JSON text, signed as sent (`op_from`)
    pub op: String,
    // what the signer saw: the names log's length and its head there (hex,
    // empty for none), and its own time; all signed
    pub names: u64,
    pub head: String,
    pub at: u64,
    pub signature: String,
}

// one change as kept, with the names log's length when the Worker took it
// (never below what the signer saw; checked against the change's own time)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Stored {
    #[serde(flatten)]
    pub change: Change,
    #[serde(rename = "namesAt")]
    pub names_at: u64,
    pub hash: String,
    // the users Worker's word on its place: its names key's signature over
    // the record, the index, this hash and the one before (`attest_bytes`).
    // The Worker orders a record; devices and boxes take a change only with
    // it, so nobody but the Worker can make another history, and a Worker
    // that makes two is caught by the two signatures
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub attest: String,
}

pub const ATTEST_DOMAIN: &[u8] = b"commonty access place v1\n";

pub fn attest_bytes(owner: &Key, record: &Key, index: u64, hash: &[u8; 32], prev: &[u8; 32]) -> Vec<u8> {
    let mut b = ATTEST_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(record);
    b.extend_from_slice(&index.to_be_bytes());
    b.extend_from_slice(hash);
    b.extend_from_slice(prev);
    b
}

/// Whether a change carries the users Worker's word on its place after
/// `prev`: its hash and the names key's signature over it. Needs no names
/// log, so a change that reaches a node before the log it counts on can be
/// held as the Worker's; nothing else about it is checked
pub fn placed_by(owner: &Key, record: &Key, prev: &[u8; 32], s: &Stored, names: &Key) -> bool {
    let head = stored_hash(prev, &s.change, s.names_at);
    let mut sig = [0u8; 64];
    hex::encode(head) == s.hash
        && hex::decode_to_slice(&s.attest, &mut sig).is_ok()
        && VerifyingKey::from_bytes(names)
            .is_ok_and(|k| k.verify_strict(&attest_bytes(owner, record, s.change.index, &head, prev), &Signature::from_bytes(&sig)).is_ok())
}

// where in the names log a signer stood: its length, and the hash there
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub names: u64,
    pub head: [u8; 32],
    pub at: u64,
}

// the bytes a way signs for a change
#[allow(clippy::too_many_arguments)]
pub fn change_bytes(owner: &Key, record: &Key, index: u64, account: &Key, by: &Key, op: &str, seen: &Seen) -> Vec<u8> {
    let mut b = Vec::with_capacity(ACCESS_DOMAIN.len() + 32 * 5 + 8 * 3 + 32);
    b.extend_from_slice(ACCESS_DOMAIN);
    b.extend_from_slice(owner);
    b.extend_from_slice(record);
    b.extend_from_slice(&index.to_be_bytes());
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&Sha256::digest(op.as_bytes()));
    b.extend_from_slice(&seen.names.to_be_bytes());
    b.extend_from_slice(&seen.head);
    b.extend_from_slice(&seen.at.to_be_bytes());
    b
}

fn head_of(names: &[Record], n: u64) -> Result<[u8; 32], Failure> {
    if n == 0 {
        return Ok([0; 32]);
    }
    let r = names.get((n - 1) as usize).ok_or_else(|| Failure::Access("Names".into()))?;
    hex32(&r.hash).map_err(|_| Failure::Corrupt(n - 1))
}

fn seen_of_change(c: &Change) -> Result<Seen, Failure> {
    let head = if c.head.is_empty() { [0; 32] } else { hex32(&c.head).map_err(Failure::Malformed)? };
    Ok(Seen {
        names: c.names,
        head,
        at: c.at,
    })
}

// The names-log position a change is judged at, `names_at`: never before
// what its signer saw, whose head must be the log's; its own time within the
// log times around that position, so no rule ever runs on a Worker's clock.
fn place_ok(names: &[Record], c: &Change, names_at: u64) -> Result<(), Failure> {
    let seen = seen_of_change(c)?;
    if seen.names > names_at || names_at > names.len() as u64 || names_at - seen.names > NAMES_BEHIND {
        return Err(Failure::Access("Names".into()));
    }
    if head_of(names, seen.names)? != seen.head {
        return Err(Failure::Access("Names".into()));
    }
    if names_at > 0 && c.at < names[(names_at - 1) as usize].at {
        return Err(Failure::Access("Time".into()));
    }
    if let Some(r) = names.get(names_at as usize) {
        if c.at > r.at {
            return Err(Failure::Access("Time".into()));
        }
    }
    Ok(())
}

pub fn mine_bytes(owner: &Key, account: &Key, by: &Key, at: u64) -> Vec<u8> {
    let mut b = Vec::with_capacity(READ_DOMAIN.len() + 32 * 3 + 8);
    b.extend_from_slice(READ_DOMAIN);
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&at.to_be_bytes());
    b
}

// what the first change of a record says
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Create {
    pub kind: Kind,
    // the organisation's key in the names log; a personal record's is its person
    pub whose: Key,
}

#[derive(Clone, Debug)]
pub enum Parsed {
    Create(Create),
    Op(Op),
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Family => "family",
        Kind::Work => "work",
        Kind::Personal => "personal",
    }
}

fn role_from(s: &str) -> Option<Role> {
    match s {
        "owner" => Some(Role::Owner),
        "admin" => Some(Role::Admin),
        "member" => Some(Role::Member),
        "guest" => Some(Role::Guest),
        _ => None,
    }
}

pub fn role_name(r: Role) -> &'static str {
    match r {
        Role::Owner => "owner",
        Role::Admin => "admin",
        Role::Member => "member",
        Role::Guest => "guest",
    }
}

fn rung_from(s: &str) -> Option<Rung> {
    match s {
        "read" => Some(Rung::Read),
        "comment" => Some(Rung::Comment),
        "write" => Some(Rung::Write),
        "manage" => Some(Rung::Manage),
        "owner" => Some(Rung::Owner),
        _ => None,
    }
}

pub fn rung_name(r: Rung) -> &'static str {
    match r {
        Rung::Read => "read",
        Rung::Comment => "comment",
        Rung::Write => "write",
        Rung::Manage => "manage",
        Rung::Owner => "owner",
    }
}

fn service_from(s: &str) -> Option<Service> {
    match s {
        "files" => Some(Service::Files),
        "git" => Some(Service::Git),
        "photos" => Some(Service::Photos),
        "movies" => Some(Service::Movies),
        _ => None,
    }
}

/// The apps an organisation may hide in its space, by bit (org::Settings's
/// `hidden`; the app's apps.rs names them the same)
pub const HIDEABLE: [&str; 7] = ["files", "photos", "git", "games", "computers", "sites", "movies"];

/// A hidden mask as the apps' names
pub fn hidden_names(mask: u8) -> Vec<&'static str> {
    HIDEABLE.iter().enumerate().filter(|(i, _)| mask & (1 << i) != 0).map(|(_, n)| *n).collect()
}

/// Apps' names as a hidden mask; None for one that cannot be hidden
pub fn hidden_mask(names: &[&str]) -> Option<u8> {
    names.iter().try_fold(0u8, |m, n| Some(m | 1 << HIDEABLE.iter().position(|h| h == n)?))
}

pub fn service_name(s: Service) -> &'static str {
    match s {
        Service::Files => "files",
        Service::Git => "git",
        Service::Photos => "photos",
        Service::Movies => "movies",
    }
}

fn bad() -> Failure {
    Failure::Malformed(Malformed::Json)
}

fn key_of(v: &Value) -> Result<Key, Failure> {
    hex32(v.as_str().ok_or_else(bad)?).map_err(Failure::Malformed)
}

fn str_of<'a>(v: &'a Value, f: &str) -> Result<&'a str, Failure> {
    v[f].as_str().ok_or_else(bad)
}

pub fn where_from(v: &Value) -> Result<Where, Failure> {
    if v.as_str() == Some("everything") {
        return Ok(Where::Everything);
    }
    if let Some(s) = v["service"].as_str() {
        return Ok(Where::Service(service_from(s).ok_or_else(bad)?));
    }
    let t = v["thing"].as_array().ok_or_else(bad)?;
    if t.len() != 2 {
        return Err(bad());
    }
    let s = service_from(t[0].as_str().ok_or_else(bad)?).ok_or_else(bad)?;
    Ok(Where::Thing(s, key_of(&t[1])?))
}

pub fn where_json(w: &Where) -> Value {
    match w {
        Where::Everything => json!("everything"),
        Where::Service(s) => json!({ "service": service_name(*s) }),
        Where::Thing(s, t) => json!({ "thing": [service_name(*s), hex::encode(t)] }),
    }
}

pub fn who_from(v: &Value) -> Result<Who, Failure> {
    if let Some(p) = v.get("person") {
        return Ok(Who::Person(key_of(p)?));
    }
    Ok(Who::Team(v["team"].as_u64().ok_or_else(bad)?))
}

pub fn who_json(w: &Who) -> Value {
    match w {
        Who::Person(k) => json!({ "person": hex::encode(k) }),
        Who::Team(t) => json!({ "team": t }),
    }
}

// a change's text into the rules' terms; anything else is malformed
pub fn op_from(text: &str) -> Result<Parsed, Failure> {
    if text.len() > OP_MAX {
        return Err(bad());
    }
    let v: Value = serde_json::from_str(text).map_err(|_| bad())?;
    let op = match str_of(&v, "do")? {
        "create" => {
            let kind = match str_of(&v, "kind")? {
                "family" => Kind::Family,
                "work" => Kind::Work,
                "personal" => Kind::Personal,
                _ => return Err(bad()),
            };
            let whose = key_of(&v["whose"])?;
            return Ok(Parsed::Create(Create { kind, whose }));
        }
        "add" => Op::Add(key_of(&v["key"])?, role_from(str_of(&v, "role")?).ok_or_else(bad)?),
        "setRole" => Op::SetRole(key_of(&v["key"])?, role_from(str_of(&v, "role")?).ok_or_else(bad)?),
        "remove" => Op::Remove(key_of(&v["key"])?),
        "leave" => Op::Leave,
        "configure" => Op::Configure(Settings {
            storage: match str_of(&v, "storage")? {
                "shared" => StorageMode::Shared,
                "owners" => StorageMode::Owners,
                _ => return Err(bad()),
            },
            leaving: match str_of(&v, "leaving")? {
                "go" => Leaving::Go,
                "stay" => Leaving::Stay,
                _ => return Err(bad()),
            },
            removers: match str_of(&v, "removers")? {
                "owners" => Removers::Owners,
                "ownersAndAdmins" => Removers::OwnersAndAdmins,
                _ => return Err(bad()),
            },
            // the hidden apps change only by "hide"
            hidden: 0,
        }),
        "hide" => {
            let names = v["apps"].as_array().ok_or_else(bad)?.iter().map(|n| n.as_str().ok_or_else(bad)).collect::<Result<Vec<_>, _>>()?;
            Op::Hide(hidden_mask(&names).ok_or_else(bad)?)
        }
        "grant" => Op::Grant(Grant {
            who: who_from(&v["who"])?,
            rung: rung_from(str_of(&v, "rung")?).ok_or_else(bad)?,
            at: where_from(&v["at"])?,
        }),
        "ungrant" => Op::Ungrant(who_from(&v["who"])?, where_from(&v["at"])?),
        "addTeam" => {
            let name = str_of(&v, "name")?;
            if name.is_empty() || name.len() > access::TEAM_NAME || name.chars().any(char::is_control) {
                return Err(bad());
            }
            Op::AddTeam(name.as_bytes().to_vec())
        }
        "dropTeam" => Op::DropTeam(v["team"].as_u64().ok_or_else(bad)?),
        "join" => Op::Join(v["team"].as_u64().ok_or_else(bad)?, key_of(&v["key"])?),
        "part" => Op::Part(v["team"].as_u64().ok_or_else(bad)?, key_of(&v["key"])?),
        "succeed" => Op::Succeed,
        "close" => Op::Close,
        "open" => Op::Open(service_from(str_of(&v, "service")?).ok_or_else(bad)?),
        _ => return Err(bad()),
    };
    Ok(Parsed::Op(op))
}

// the keys a change gives something to: each must be a person of the fleet
fn named_people(a: &Access, op: &Op) -> Vec<Key> {
    match op {
        Op::Add(k, _) | Op::Join(_, k) => vec![*k],
        Op::Grant(g) => match g.who {
            // a grant changed for someone already in passes, as taking one back does
            Who::Person(k) if !belongs(a, &k) => vec![k],
            _ => vec![],
        },
        _ => vec![],
    }
}

fn refused(r: access::Refused) -> Failure {
    Failure::Access(format!("{r:?}"))
}

// each role holder's last sign-in, in the record's order
fn seen_of(a: &Access, names: &log::Names) -> Vec<u64> {
    a.org
        .members
        .iter()
        .map(|m| match log::account_of(&names.accounts, &m.key) {
            Some(i) if !log::is_removed(names, &m.key) => names.accounts[i].seen,
            _ => 0,
        })
        .collect()
}

// One record as the Worker keeps it: its folded state and where it stands,
// never its changes (they stay in storage)
#[derive(Clone, Debug)]
pub struct Held {
    pub id: Key,
    pub create: Create,
    pub access: Access,
    pub head: [u8; 32],
    pub len: u64,
    pub last_at: u64,
    pub last_names_at: u64,
    // (time, take-back?) of the last day's changes
    pub recent: Vec<(u64, bool)>,
    // changes that were not take-backs, in all
    pub lasting: u64,
    // did not read back at a cold start: served, never changed
    pub quarantined: bool,
}

impl Held {
    fn new(id: Key, create: Create, access: Access) -> Held {
        Held { id, create, access, head: [0; 32], len: 0, last_at: 0, last_names_at: 0, recent: Vec::new(), lasting: 0, quarantined: false }
    }

    // a change taken: the record after it
    fn took(&mut self, access: Access, s: &Stored, head: [u8; 32]) {
        let back = matches!(op_from(&s.change.op), Ok(Parsed::Op(op)) if takes_back(&op));
        self.access = access;
        self.head = head;
        self.len += 1;
        self.last_at = s.change.at;
        self.last_names_at = s.names_at;
        if !back && self.len > 1 {
            self.lasting += 1;
        }
        let from = s.change.at.saturating_sub(DAY);
        self.recent.retain(|(t, _)| *t >= from);
        self.recent.push((s.change.at, back));
    }

    fn snapshot(&self) -> String {
        json!({
            "id": hex::encode(self.id), "kind": kind_name(self.create.kind), "whose": hex::encode(self.create.whose),
            "access": crate::snapshot::to_json(&self.access), "head": hex::encode(self.head), "len": self.len,
            "lastAt": self.last_at, "lastNamesAt": self.last_names_at,
            "recent": self.recent.iter().map(|(t, b)| json!([t, b])).collect::<Vec<_>>(), "lasting": self.lasting,
        })
        .to_string()
    }

    fn from_snapshot(v: &Value) -> Option<Held> {
        let kind = match v["kind"].as_str()? {
            "family" => Kind::Family,
            "work" => Kind::Work,
            "personal" => Kind::Personal,
            _ => return None,
        };
        Some(Held {
            id: hex32(v["id"].as_str()?).ok()?,
            create: Create { kind, whose: hex32(v["whose"].as_str()?).ok()? },
            access: crate::snapshot::from_json(&v["access"])?,
            head: hex32(v["head"].as_str()?).ok()?,
            len: v["len"].as_u64()?,
            last_at: v["lastAt"].as_u64()?,
            last_names_at: v["lastNamesAt"].as_u64()?,
            recent: v["recent"].as_array()?.iter().map(|p| Some((p[0].as_u64()?, p[1].as_bool()?))).collect::<Option<Vec<_>>>()?,
            lasting: v["lasting"].as_u64()?,
            quarantined: false,
        })
    }
}

// What a device holds of a record it checked: its state and every change.
#[derive(Clone, Debug)]
pub struct Chain {
    pub id: Key,
    pub create: Create,
    pub access: Access,
    pub head: [u8; 32],
    pub changes: Vec<Stored>,
}

fn check_signature(owner: &Key, c: &Change) -> Result<(Key, Key, Key), Failure> {
    let seen = seen_of_change(c)?;
    let record = hex32(&c.record).map_err(Failure::Malformed)?;
    let account = hex32(&c.account).map_err(Failure::Malformed)?;
    let by = hex32(&c.by).map_err(Failure::Malformed)?;
    let mut sig = [0u8; 64];
    hex::decode_to_slice(&c.signature, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
    let k = VerifyingKey::from_bytes(&by).map_err(|_| Failure::BadSignature)?;
    k.verify_strict(&change_bytes(owner, &record, c.index, &account, &by, &c.op, &seen), &Signature::from_bytes(&sig))
        .map_err(|_| Failure::BadSignature)?;
    Ok((record, account, by))
}

// The rules for one change, against the names log `st` as it stands: the
// signer speaks for a person of the fleet, the people it names are persons of
// the fleet, and the record's rules take it. Returns the record after it.
// Sharing changes obey the same pending-removal policy as names changes.
// Taking access away asks for Remove; every other change asks for Grant.
fn change_power(op: &Parsed) -> signin::Power {
    match op {
        Parsed::Op(op) if takes_back(op) => signin::Power::Remove,
        _ => signin::Power::Grant,
    }
}

pub fn admit(
    owner: &Key,
    st: &State,
    chain: Option<&Held>,
    c: &Change,
    at: u64,
) -> Result<(Create, Access), Failure> {
    let (_, account, by) = check_signature(owner, c)?;
    if !log::is_member(&st.names, &account) {
        return Err(Failure::Refused(log::Refused::NoAccount));
    }
    if signin::find(&st.signin, &account).is_none() || !signin::speaker_ok(&st.signin, &st.names, &account, &by) {
        return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
    }
    let parsed = op_from(&c.op)?;
    signin::may_in(&st.signin, &account, &[], &by, change_power(&parsed)).map_err(Failure::SignIn)?;
    match (chain, parsed) {
        (None, Parsed::Create(cr)) => {
            if c.index != 0 {
                return Err(Failure::Access("Index".into()));
            }
            if hex32(&c.record).ok() != Some(record_id(owner, &cr.whose)) {
                return Err(Failure::Access("Record".into()));
            }
            match cr.kind {
                Kind::Personal => {
                    if cr.whose != account {
                        return Err(refused(access::Refused::NotAllowed));
                    }
                }
                Kind::Family | Kind::Work => {
                    // only its founder starts an organisation's record
                    let i = log::account_of(&st.names.accounts, &cr.whose)
                        .ok_or(Failure::Refused(log::Refused::NoAccount))?;
                    match st.names.accounts[i].kind {
                        AccountKind::Organisation(f) if f == account => {}
                        _ => return Err(refused(access::Refused::NotAllowed)),
                    }
                }
            }
            Ok((cr, new_access(account, cr.kind, at)))
        }
        (Some(ch), Parsed::Op(op)) => {
            if c.index != ch.len {
                return Err(Failure::Access("Index".into()));
            }
            if ch.quarantined {
                return Err(Failure::Access("Quarantined".into()));
            }
            if !takes_back(&op) && (day_full_recent(&ch.recent, c.at) || ch.lasting >= RECORD_CHANGES) {
                return Err(refused(access::Refused::Full));
            }
            for k in named_people(&ch.access, &op) {
                if !log::is_member(&st.names, &k) {
                    return Err(Failure::Refused(log::Refused::NoAccount));
                }
            }
            let mut a = ch.access.clone();
            let seen = seen_of(&a, &st.names);
            act(&mut a, &account, &op, at, &seen).map_err(refused)?;
            Ok((ch.create, a))
        }
        _ => Err(Failure::Access("Index".into())),
    }
}

fn stored_hash(prev: &[u8; 32], s: &Change, names_at: u64) -> [u8; 32] {
    let at = s.at;
    let mut b = Vec::new();
    b.extend_from_slice(s.record.as_bytes());
    b.push(0);
    b.extend_from_slice(s.account.as_bytes());
    b.push(0);
    b.extend_from_slice(s.by.as_bytes());
    b.push(0);
    b.extend_from_slice(s.op.as_bytes());
    b.push(0);
    b.extend_from_slice(&names_at.to_be_bytes());
    b.extend_from_slice(&s.names.to_be_bytes());
    b.extend_from_slice(s.head.as_bytes());
    chain(prev, s.index, at, &b, s.signature.as_bytes())
}

// what a cold start knows of a record without its snapshot
#[derive(Clone, Debug)]
pub struct Indexed {
    pub whose: Key,
    pub kind: Kind,
    pub last_at: u64,
}

// Every record the Worker keeps. Its changes live in storage under
// `~a:<id>:<index>`, after every key a cold start loads; natively (tests, the
// local service) they are kept here too, in `pages`, and the snapshots and
// marks in `cold`. On Cloudflare `cold` holds only what the object was just
// given to answer a request.
#[derive(Clone, Debug, Default)]
pub struct Book {
    // the records whose snapshots are loaded
    pub chains: BTreeMap<Key, Held>,
    pub index: BTreeMap<Key, Indexed>,
    pub cold: BTreeMap<String, String>,
    // a listing the object was given: (prefix, keys)
    pub listed: Option<(String, Vec<String>)>,
    // a person's or organisation's record
    pub whose: BTreeMap<Key, Key>,
    // the latest time of any change: names records are never dated before it
    pub latest_at: u64,
    pub pages: BTreeMap<String, String>,
    // SNAPSHOT_MAX, but for tests
    pub snapshot_max: Option<usize>,
    // the names key, which signs each change's place (`Stored::attest`)
    pub attester: Option<ed25519_dalek::SigningKey>,
}

pub fn stored_key(id: &Key, index: u64) -> String {
    format!("{STORED}{}:{:020}", hex::encode(id), index)
}

pub fn snapshot_key(id: &Key) -> String {
    format!("{SNAPSHOT}{}", hex::encode(id))
}

fn mark_prefix(account: &Key) -> String {
    format!("{MARK}{}:", hex::encode(account))
}

// everyone a record names: its role holders, people granted, team members,
// and whose it is
fn people(a: &Access, whose: &Key) -> std::collections::BTreeSet<Key> {
    let mut out: std::collections::BTreeSet<Key> = a.org.members.iter().map(|m| m.key).collect();
    for g in &a.grants {
        if let Who::Person(p) = g.who {
            out.insert(p);
        }
    }
    for t in &a.teams {
        out.extend(t.people.iter().copied());
    }
    out.insert(*whose);
    out
}

fn kind_from(s: &str) -> Option<Kind> {
    match s {
        "family" => Some(Kind::Family),
        "work" => Some(Kind::Work),
        "personal" => Some(Kind::Personal),
        _ => None,
    }
}

impl Book {
    // An expired account's own record and its marks, from memory (closing.rs;
    // the caller deletes them from storage). It never comes back: nobody
    // speaks for that account any more.
    pub fn forget(&mut self, id: &Key, account: &Key) {
        self.chains.remove(id);
        self.index.remove(id);
        self.whose.retain(|_, r| r != id);
        let snap = snapshot_key(id);
        let marks = mark_prefix(account);
        self.cold.retain(|k, _| *k != snap && !k.starts_with(&marks));
        let changes = format!("{STORED}{}:", hex::encode(id));
        self.pages.retain(|k, _| !k.starts_with(&changes));
    }

    // The record's snapshot in memory, read now if the object holds it, else
    // the storage key to read first. A record not in the index has none.
    pub fn ensure(&mut self, id: &Key) -> Result<(), String> {
        if self.chains.contains_key(id) {
            return Ok(());
        }
        let Some(ix) = self.index.get(id).cloned() else {
            return Ok(());
        };
        let key = snapshot_key(id);
        let Some(text) = self.cold.get(&key).cloned() else {
            return Err(key);
        };
        if cfg!(target_arch = "wasm32") {
            self.cold.remove(&key);
        }
        let held = serde_json::from_str::<Value>(&text).ok().and_then(|v| Held::from_snapshot(&v)).filter(|h| h.id == *id);
        let h = held.unwrap_or_else(|| {
            // its id stays taken, and its organisation's or person's record
            // with it: nobody starts it again
            #[cfg(not(target_arch = "wasm32"))]
            eprintln!("access record {}: its snapshot does not read; quarantined", hex::encode(id));
            let mut h = Held::new(*id, Create { kind: ix.kind, whose: ix.whose }, new_access([0; 32], Kind::Work, 0));
            h.quarantined = true;
            h.len = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["len"].as_u64()).unwrap_or(0);
            h
        });
        while self.chains.len() >= LOADED {
            let Some(k) = self.chains.keys().next().copied() else { break };
            self.chains.remove(&k);
        }
        self.chains.insert(*id, h);
        Ok(())
    }

    // a stored value the object read because a request needed it (None: not there)
    pub fn supply(&mut self, key: &str, value: Option<String>) {
        if key.starts_with(SNAPSHOT) {
            self.cold.insert(key.to_string(), value.unwrap_or_default());
        }
    }

    // A new change from a device: checked whole first, so nothing about which
    // records exist is said to anyone who is not a member speaking.
    pub fn post(&mut self, owner: &Key, st: &State, holds: &[crate::held::Held], names: &[Record], body: &[u8], now: u64) -> Result<Reply, Failure> {
        if body.len() > OP_MAX * 2 + 1024 {
            return Err(bad());
        }
        let c: Change = serde_json::from_slice(body).map_err(|_| bad())?;
        let id = hex32(&c.record).map_err(Failure::Malformed)?;
        let names_at = names.len() as u64;
        let ch = self.chains.get(&id);
        // who signs, and that they speak for a member, before anything else
        // is said about the record
        let (cr, a) = admit(owner, st, ch, &c, c.at)?;
        let account = hex32(&c.account).map_err(Failure::Malformed)?;
        let by = hex32(&c.by).map_err(Failure::Malformed)?;
        crate::held::permits(st, holds.iter(), &account, &by, change_power(&op_from(&c.op)?))?;
        // never ahead of the Worker: the log records after it come later, so
        // every check after takes it as the Worker did
        if c.at > now || now - c.at > AT_SLACK {
            return Err(Failure::Access("Time".into()));
        }
        if let Some(h) = ch {
            if c.at < h.last_at || names_at < h.last_names_at {
                return Err(Failure::Access("Time".into()));
            }
        }
        place_ok(names, &c, names_at)?;
        if ch.is_none() && self.whose.contains_key(&cr.whose) {
            return Err(Failure::Access("Exists".into()));
        }
        let prev = ch.map(|c| c.head).unwrap_or([0; 32]);
        let head = stored_hash(&prev, &c, names_at);
        let attest = match &self.attester {
            Some(k) => {
                use ed25519_dalek::Signer;
                hex::encode(k.sign(&attest_bytes(owner, &id, c.index, &head, &prev)).to_bytes())
            }
            None => String::new(),
        };
        let s = Stored {
            change: c,
            names_at,
            hash: hex::encode(head),
            attest,
        };
        let index = s.change.index;
        let text = serde_json::to_string(&s).map_err(|_| bad())?;
        let back = matches!(op_from(&s.change.op), Ok(Parsed::Op(op)) if takes_back(&op));
        let headroom = snapshot_headroom(&a);
        // who the record reached before: (everyone it names, who belongs)
        let before: std::collections::BTreeMap<Key, bool> = match self.chains.get(&id) {
            Some(h) => people(&h.access, &h.create.whose)
                .into_iter()
                .map(|k| (k, belongs(&h.access, &k) || k == h.create.whose))
                .collect(),
            None => Default::default(),
        };
        let mut held = match self.chains.get(&id) {
            Some(h) => h.clone(),
            None => Held::new(id, cr, a.clone()),
        };
        held.took(a, &s, head);
        let snap = held.snapshot();
        if !back && snap.len() + headroom > self.snapshot_max.unwrap_or(SNAPSHOT_MAX) {
            return Err(refused(access::Refused::Full));
        }
        let mut w = Writes::default();
        w.put.insert(stored_key(&id, index), text.clone());
        // who belongs to it, for `mine`, changed only where it changed
        let after = people(&held.access, &cr.whose);
        let mut all: Vec<Key> = before.keys().copied().collect();
        all.extend(after.iter().copied());
        all.sort();
        all.dedup();
        for k in all {
            let was = before.get(&k).copied().unwrap_or(false);
            let is = belongs(&held.access, &k) || k == cr.whose;
            if was == is {
                continue;
            }
            let mark = format!("{}{}", mark_prefix(&k), hex::encode(id));
            if is {
                w.put.insert(mark.clone(), "1".into());
                if cfg!(not(target_arch = "wasm32")) {
                    self.cold.insert(mark, "1".into());
                }
            } else {
                w.delete.push(mark.clone());
                self.cold.remove(&mark);
            }
        }
        let ix = json!({ "whose": hex::encode(cr.whose), "kind": kind_name(cr.kind), "lastAt": held.last_at });
        w.put.insert(format!("{INDEX}{}", hex::encode(id)), ix.to_string());
        self.index.insert(id, Indexed { whose: cr.whose, kind: cr.kind, last_at: held.last_at });
        if cfg!(not(target_arch = "wasm32")) {
            self.cold.insert(snapshot_key(&id), snap.clone());
        }
        w.put.insert(snapshot_key(&id), snap);
        if cfg!(not(target_arch = "wasm32")) {
            self.pages.insert(stored_key(&id, index), text);
        }
        self.latest_at = self.latest_at.max(s.change.at);
        self.whose.insert(cr.whose, id);
        self.chains.insert(id, held);
        let mut r = Reply::json(json!({ "index": index, "hash": hex::encode(head) }));
        r.writes = w;
        Ok(r)
    }

    // A page of a record, to someone who belongs to it now, signed for by
    // one of their ways. Natively answered here; on Cloudflare the object
    // reads the page from storage (`Reply::page`).
    pub fn read(&self, owner: &Key, st: &State, holds: &[crate::held::Held], body: &[u8], now: u64) -> Result<Reply, Failure> {
        #[derive(Deserialize)]
        struct Req {
            record: String,
            from: u64,
            account: String,
            by: String,
            at: u64,
            signature: String,
        }
        let r: Req = serde_json::from_slice(body).map_err(|_| bad())?;
        let record = hex32(&r.record).map_err(Failure::Malformed)?;
        let account = hex32(&r.account).map_err(Failure::Malformed)?;
        let by = hex32(&r.by).map_err(Failure::Malformed)?;
        let mut sig = [0u8; 64];
        hex::decode_to_slice(&r.signature, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
        let key = VerifyingKey::from_bytes(&by).map_err(|_| Failure::BadSignature)?;
        key.verify_strict(&page_bytes(owner, &record, r.from, &account, &by, r.at), &Signature::from_bytes(&sig))
            .map_err(|_| Failure::BadSignature)?;
        if r.at.abs_diff(now) > AT_SLACK {
            return Err(Failure::SignIn(signin::SignInRefused::Replayed));
        }
        if !log::is_member(&st.names, &account)
            || signin::find(&st.signin, &account).is_none()
            || !signin::speaker_ok(&st.signin, &st.names, &account, &by)
        {
            return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
        }
        crate::held::permits(st, holds.iter(), &account, &by, signin::Power::Use)?;
        // the same answer whether the record is not there or not theirs
        let held = self
            .chains
            .get(&record)
            .filter(|h| belongs(&h.access, &account) || h.create.whose == account)
            .ok_or_else(|| Failure::Access("NotHolder".into()))?;
        let from = r.from.min(held.len);
        let to = from.saturating_add(PAGE).min(held.len);
        let mut reply = Reply::json(Value::Null);
        reply.page = Some(Box::new(crate::service::Page {
            record: hex::encode(record),
            start: stored_key(&record, from),
            end: stored_key(&record, to),
            count: held.len,
        }));
        if cfg!(not(target_arch = "wasm32")) {
            let changes: Vec<Value> = self
                .pages
                .range(stored_key(&record, from)..stored_key(&record, to))
                .filter_map(|(_, v)| serde_json::from_str(v).ok())
                .collect();
            reply.body = json!({ "record": hex::encode(record), "count": held.len, "changes": changes }).to_string();
        }
        Ok(reply)
    }

    // the records an account belongs to, signed for by one of its ways
    pub fn mine(&mut self, owner: &Key, st: &State, holds: &[crate::held::Held], body: &[u8], now: u64) -> Result<Reply, Failure> {
        #[derive(Deserialize)]
        struct Req {
            account: String,
            by: String,
            at: u64,
            signature: String,
        }
        let r: Req = serde_json::from_slice(body).map_err(|_| bad())?;
        let account = hex32(&r.account).map_err(Failure::Malformed)?;
        let by = hex32(&r.by).map_err(Failure::Malformed)?;
        let mut sig = [0u8; 64];
        hex::decode_to_slice(&r.signature, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
        let key = VerifyingKey::from_bytes(&by).map_err(|_| Failure::BadSignature)?;
        key.verify_strict(&mine_bytes(owner, &account, &by, r.at), &Signature::from_bytes(&sig))
            .map_err(|_| Failure::BadSignature)?;
        if r.at.abs_diff(now) > AT_SLACK {
            return Err(Failure::SignIn(signin::SignInRefused::Replayed));
        }
        if !log::is_member(&st.names, &account)
            || signin::find(&st.signin, &account).is_none()
            || !signin::speaker_ok(&st.signin, &st.names, &account, &by)
        {
            return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
        }
        crate::held::permits(st, holds.iter(), &account, &by, signin::Power::Use)?;
        // the account's marks: natively here, on Cloudflare listed for this
        // request from storage
        let prefix = mark_prefix(&account);
        let keys: Vec<String> = if cfg!(target_arch = "wasm32") {
            match self.listed.take() {
                Some((p, keys)) if p == prefix => keys,
                _ => {
                    let mut r = Reply::json(Value::Null);
                    r.list = Some(prefix);
                    return Ok(r);
                }
            }
        } else {
            self.cold.range(prefix.clone()..).take_while(|(k, _)| k.starts_with(&prefix)).map(|(k, _)| k.clone()).collect()
        };
        let list: Vec<Value> = keys
            .iter()
            .filter_map(|k| hex32(k.strip_prefix(&prefix)?).ok())
            .filter_map(|id| {
                let ix = self.index.get(&id)?;
                Some(json!({ "record": hex::encode(id), "whose": hex::encode(ix.whose), "kind": kind_name(ix.kind) }))
            })
            .collect();
        Ok(Reply::json(json!(list)))
    }

    // What a cold start reads back: each record's index entry, never its
    // snapshot or changes (read when a request needs them). An entry that
    // does not read is that record's alone: kept out (and said so), every
    // other record and the names log serve on. Natively the changes,
    // snapshots and marks come along too (`pages`, `cold`).
    pub fn restore(stored: Vec<(String, String)>) -> Book {
        let mut book = Book::default();
        for (k, v) in stored {
            if k.starts_with(STORED) {
                book.pages.insert(k, v);
                continue;
            }
            if k.starts_with(SNAPSHOT) || k.starts_with(MARK) {
                book.cold.insert(k, v);
                continue;
            }
            let Some(id) = k.strip_prefix(INDEX) else { continue };
            let ix = serde_json::from_str::<Value>(&v).ok().and_then(|v| {
                Some(Indexed {
                    whose: hex32(v["whose"].as_str()?).ok()?,
                    kind: kind_from(v["kind"].as_str()?)?,
                    last_at: v["lastAt"].as_u64()?,
                })
            });
            match (hex32(id), ix) {
                (Ok(id), Some(ix)) => {
                    book.latest_at = book.latest_at.max(ix.last_at);
                    book.whose.insert(ix.whose, id);
                    book.index.insert(id, ix);
                }
                _ => {
                    #[cfg(not(target_arch = "wasm32"))]
                    eprintln!("access record {id}: its index entry does not read; kept out");
                }
            }
        }
        book
    }
}

// What a device or box runs on a record it fetched: every change checked
// whole, in order, each against the names log replayed up to where it came in.
// `names` is the log as `check_log` took it; with `admins` its signatures are
// checked again. `now` is the checker's own clock: a change dated after it
// (beyond AT_SLACK) is refused, whatever the log says.
// A record checked change by change, so a device that keeps one checks only
// what is new: the names log applied as far as the last change saw it, and
// the record folded so far.
#[derive(Clone, Debug)]
pub struct Checker {
    owner: Key,
    admins: Option<Vec<String>>,
    // the users Worker's names key: every change must carry its word
    attester: Option<Key>,
    id: Key,
    st: State,
    applied: u64,
    held: Option<Held>,
    prev_at: u64,
    pub changes: Vec<Stored>,
}

impl Checker {
    // `admins`: the fleet's admin keys, to check the names log's signatures
    // too (None when they were checked already)
    pub fn new(owner: &Key, admins: Option<&[String]>, id: &Key) -> Checker {
        Checker {
            owner: *owner,
            admins: admins.map(|a| a.to_vec()),
            attester: None,
            id: *id,
            st: State::new(*owner),
            applied: 0,
            held: None,
            prev_at: 0,
            changes: Vec::new(),
        }
    }

    // every change from now on must carry the users Worker's word on its
    // place, signed with this key (fleet.json's usersNamesKey)
    pub fn attested_by(mut self, key: Option<Key>) -> Checker {
        self.attester = key;
        self
    }

    pub fn len(&self) -> u64 {
        self.changes.len() as u64
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    // the record as folded so far
    pub fn access(&self) -> Option<&Access> {
        self.held.as_ref().map(|h| &h.access)
    }

    // the next change, against the names log as it stood when it came in
    pub fn feed(&mut self, names: &[Record], s: &Stored, now: u64) -> Result<(), Failure> {
        let i = self.changes.len() as u64;
        if s.change.index != i || hex32(&s.change.record).ok() != Some(self.id) || s.change.at < self.prev_at {
            return Err(Failure::Corrupt(i));
        }
        if s.change.at > now.saturating_add(AT_SLACK) {
            return Err(Failure::Access("Time".into()));
        }
        place_ok(names, &s.change, s.names_at).map_err(|_| Failure::Corrupt(i))?;
        if s.names_at > names.len() as u64 || s.names_at < self.applied {
            return Err(Failure::Corrupt(i));
        }
        while self.applied < s.names_at {
            let r = &names[self.applied as usize];
            let kind = LogKind::from_path(&r.signed.action).ok_or(Failure::Corrupt(self.applied))?;
            let p = crate::wire::to_entry(&self.owner, kind, &r.signed, r.at).map_err(Failure::Malformed)?;
            if let Some(admins) = &self.admins {
                if !crate::wire::verify(&self.owner, admins, &p) {
                    return Err(Failure::BadSignature);
                }
            }
            self.st.apply_at(&p.act, &p.by, self.applied)?;
            self.applied += 1;
        }
        let (cr, a) = admit(&self.owner, &self.st, self.held.as_ref(), &s.change, s.change.at)?;
        let prev = self.held.as_ref().map(|c| c.head).unwrap_or([0; 32]);
        let head = stored_hash(&prev, &s.change, s.names_at);
        if hex::encode(head) != s.hash {
            return Err(Failure::Corrupt(i));
        }
        if let Some(k) = &self.attester {
            let mut sig = [0u8; 64];
            hex::decode_to_slice(&s.attest, &mut sig).map_err(|_| Failure::BadSignature)?;
            let vk = VerifyingKey::from_bytes(k).map_err(|_| Failure::BadSignature)?;
            vk.verify_strict(&attest_bytes(&self.owner, &self.id, i, &head, &prev), &Signature::from_bytes(&sig))
                .map_err(|_| Failure::BadSignature)?;
        }
        self.prev_at = s.change.at;
        let id = self.id;
        let h = self.held.get_or_insert_with(|| Held::new(id, cr, a.clone()));
        h.took(a, s, head);
        self.changes.push(s.clone());
        Ok(())
    }

    pub fn chain(&self) -> Result<Chain, Failure> {
        let h = self.held.as_ref().ok_or(Failure::Corrupt(0))?;
        Ok(Chain { id: self.id, create: h.create, access: h.access.clone(), head: h.head, changes: self.changes.clone() })
    }
}

pub fn check_chain(
    owner: &Key,
    admins: Option<&[String]>,
    names: &[Record],
    id: &Key,
    changes: &[Stored],
    now: u64,
) -> Result<Chain, Failure> {
    let mut c = Checker::new(owner, admins, id);
    for s in changes {
        c.feed(names, s, now)?;
    }
    c.chain()
}

// the bounds a record is held to, and what it counts towards them
#[cfg(test)]
mod bounds {
    use super::*;

    // a change says no earlier place in the names log than the one before it,
    // and none past its end
    #[test]
    fn a_record_read_back_never_goes_back_in_the_names_log() {
        let id = [2; 32];
        let fed = |applied: u64, names_at: u64| {
            let mut c = Checker::new(&[9; 32], None, &id);
            c.applied = applied;
            let mut s = stored(r#"{"do":"addTeam","name":"Ops"}"#, 10, names_at);
            s.change.record = hex::encode(id);
            matches!(c.feed(&[], &s, 10), Err(Failure::Corrupt(0)))
        };
        assert!(fed(1, 0));
        assert!(!fed(0, 0));
    }

    const ME: Key = [1; 32];

    fn held(access: Access) -> Held {
        Held::new([2; 32], Create { kind: Kind::Work, whose: [3; 32] }, access)
    }

    fn stored(op: &str, at: u64, names_at: u64) -> Stored {
        let change = Change { record: String::new(), index: 0, account: String::new(), by: String::new(),
            op: op.into(), names: names_at, head: String::new(), at, signature: String::new() };
        Stored { change, names_at, hash: String::new(), attest: String::new() }
    }

    #[test]
    fn a_change_counts_unless_it_takes_back_or_founds() {
        let a = new_access(ME, Kind::Work, 0);
        let mut h = held(a.clone());
        h.took(a.clone(), &stored(r#"{"do":"create","kind":"work","whose":""}"#, 10, 1), [4; 32]);
        assert_eq!((h.len, h.lasting, h.head, h.last_at, h.last_names_at), (1, 0, [4; 32], 10, 1));
        h.took(a.clone(), &stored(r#"{"do":"addTeam","name":"Ops"}"#, 20, 2), [5; 32]);
        assert_eq!((h.len, h.lasting), (2, 1));
        h.took(a.clone(), &stored(r#"{"do":"leave"}"#, DAY + 15, 3), [6; 32]);
        assert_eq!((h.len, h.lasting), (3, 1));
        // the day before the last change is kept, no more
        assert_eq!(h.recent, [(20, false), (DAY + 15, true)]);
    }

    #[test]
    fn a_day_is_full_by_the_changes_in_it_take_backs_aside() {
        assert_eq!(DAY, 86_400);
        let full = vec![(100, false); DAY_CHANGES];
        assert!(!day_full_recent(&full[1..], 100));
        assert!(day_full_recent(&full, 100));
        assert!(day_full_recent(&full, 100 + DAY));
        assert!(!day_full_recent(&full, 101 + DAY));
        let mut mixed = full[1..].to_vec();
        mixed.push((100, true));
        assert!(!day_full_recent(&mixed, 100));
    }

    #[test]
    fn a_full_record_still_takes_back() {
        use ed25519_dalek::{Signer, SigningKey};
        let owner = [9; 32];
        let way = SigningKey::from_bytes(&[7; 32]);
        let me = way.verifying_key().to_bytes();
        let mut st = State::new(owner);
        st.names.accounts.push(log::Account { key: me, kind: AccountKind::Person,
            name: commonty_accounts_core::username::Name::new(b"mine").unwrap(), old: vec![], admin: false, renamed_at: 0, seen: 0 });
        st.signin.accounts.push(signin::Ways { account: me, root: me, storage: me,
            ways: vec![signin::Way { key: me, kind: signin::DEVICE }], removed: vec![], last: 0, vouched: vec![me], pending: vec![],
            vouched_adds: 1, other_adds: 0, rotations: 0, asked_at: 0, endorsed: vec![me], contested: vec![], asks: vec![], root_ask: None });
        let record = record_id(&owner, &me);
        let signed = |op: &str| {
            let seen = Seen { names: 0, head: [0; 32], at: 100 };
            let sig = way.sign(&change_bytes(&owner, &record, 1, &me, &me, op, &seen));
            Change { record: hex::encode(record), index: 1, account: hex::encode(me), by: hex::encode(me), op: op.into(),
                names: 0, head: String::new(), at: 100, signature: hex::encode(sig.to_bytes()) }
        };
        let mut h = held(new_access(me, Kind::Personal, 0));
        h.len = 1;
        let (grow, back) = (signed(r#"{"do":"addTeam","name":"Ops"}"#), signed(r#"{"do":"dropTeam","team":0}"#));
        let full = |r: Result<(Create, Access), Failure>| format!("{:?}", r.err()).contains("Full");
        assert!(!full(admit(&owner, &st, Some(&h), &grow, 100)));
        h.lasting = RECORD_CHANGES;
        assert!(full(admit(&owner, &st, Some(&h), &grow, 100)));
        assert!(!full(admit(&owner, &st, Some(&h), &back, 100)));
        h.lasting = 0;
        h.recent = vec![(100, false); DAY_CHANGES];
        assert!(full(admit(&owner, &st, Some(&h), &grow, 100)));
        assert!(!full(admit(&owner, &st, Some(&h), &back, 100)));
    }

    #[test]
    fn a_snapshot_leaves_room_for_each_key_set_a_take_back_may_move() {
        let mut a = new_access(ME, Kind::Work, 0);
        assert_eq!(snapshot_headroom(&a), 3 * KEYSET_BYTES + 4096);
        a.grants = vec![access::Grant { who: Who::Person(ME), rung: access::Rung::Read, at: access::Where::Everything }; 2];
        assert_eq!(snapshot_headroom(&a), 5 * KEYSET_BYTES + 4096);
        assert_eq!(SNAPSHOT_MAX, 1_900_000);
    }

    // only someone new to the record must be an account of the fleet: a
    // grant to one already in it passes, as taking one back does
    #[test]
    fn a_grant_names_someone_only_when_they_are_new_to_the_record() {
        let a = new_access(ME, Kind::Work, 0);
        let grant = |k| Op::Grant(access::Grant { who: Who::Person(k), rung: access::Rung::Read, at: access::Where::Everything });
        assert_eq!(named_people(&a, &grant(ME)), Vec::<Key>::new());
        assert_eq!(named_people(&a, &grant([8; 32])), vec![[8; 32]]);
    }

    #[test]
    fn only_a_take_back_asks_for_the_power_to_remove() {
        let power = |op: &str| change_power(&op_from(op).unwrap());
        assert!(power(r#"{"do":"leave"}"#) == signin::Power::Remove);
        assert!(power(r#"{"do":"addTeam","name":"Ops"}"#) == signin::Power::Grant);
    }

    // the successor is chosen by when each was last seen; a removed account
    // counts as never
    #[test]
    fn a_removed_account_was_never_seen() {
        let mut a = new_access(ME, Kind::Work, 0);
        a.org.members.push(commonty_accounts_core::org::Member { key: [8; 32], role: commonty_accounts_core::org::Role::Admin, since: 0 });
        let mut names = log::new_names([9; 32]);
        for (key, seen) in [(ME, 5), ([8; 32], 7)] {
            names.accounts.push(log::Account { key, kind: AccountKind::Person,
                name: commonty_accounts_core::username::Name::new(b"name").unwrap(), old: vec![], admin: false, renamed_at: 0, seen });
        }
        assert_eq!(seen_of(&a, &names), [5, 7]);
        names.removed.push([8; 32]);
        assert_eq!(seen_of(&a, &names), [5, 0]);
    }

    #[test]
    fn hidden_apps_named_twice_stay_hidden() {
        assert_eq!(hidden_mask(&["git", "git"]), hidden_mask(&["git"]));
    }

    #[test]
    fn forgetting_one_record_keeps_the_others() {
        let mut book = Book::default();
        let (one, other, ann, bo) = ([1; 32], [2; 32], [3; 32], [4; 32]);
        for (id, who) in [(one, ann), (other, bo)] {
            book.index.insert(id, Indexed { whose: who, kind: Kind::Work, last_at: 0 });
            book.whose.insert(who, id);
            book.cold.insert(snapshot_key(&id), "s".into());
            book.cold.insert(format!("{}{}", mark_prefix(&who), hex::encode(id)), "1".into());
            book.pages.insert(stored_key(&id, 0), "c".into());
        }
        book.forget(&one, &ann);
        assert_eq!(book.index.keys().copied().collect::<Vec<_>>(), [other]);
        assert_eq!(book.whose.values().copied().collect::<Vec<_>>(), [other]);
        assert_eq!(book.cold.keys().cloned().collect::<Vec<_>>(),
            [format!("{}{}", mark_prefix(&bo), hex::encode(other)), snapshot_key(&other)].into_iter().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>());
        assert_eq!(book.pages.keys().cloned().collect::<Vec<_>>(), [stored_key(&other, 0)]);
    }
}

#[cfg(test)]
mod hiding {
    use super::*;

    #[test]
    fn hidden_apps_by_name_and_back() {
        assert_eq!(hidden_mask(&["git", "files"]), Some(0b101));
        assert_eq!(hidden_names(0b101), ["files", "git"]);
        assert_eq!(hidden_mask(&["mail"]), None, "Mail is the person's own");
        assert!(matches!(op_from(r#"{"do":"hide","apps":["photos"]}"#), Ok(Parsed::Op(Op::Hide(0b10)))));
        assert!(matches!(op_from(r#"{"do":"open","service":"movies"}"#), Ok(Parsed::Op(Op::Open(Service::Movies)))));
        assert!(op_from(r#"{"do":"open","service":"music"}"#).is_err());
        assert!(matches!(op_from(r#"{"do":"hide","apps":["movies"]}"#), Ok(Parsed::Op(Op::Hide(0b100_0000)))));
        assert!(op_from(r#"{"do":"hide","apps":["mail"]}"#).is_err());
        assert!(op_from(r#"{"do":"hide"}"#).is_err());
    }

    // what a cold start reads back is what was kept, whatever a record holds
    #[test]
    fn a_snapshot_keeps_every_role_rung_setting_and_place() {
        use commonty_accounts_core::access::{new_access, Grant, KeySet, Kind, Rung, Service, Team, Where, Who};
        use commonty_accounts_core::org::{Leaving, Member, Removers, Role, StorageMode};
        for kind in [Kind::Family, Kind::Work, Kind::Personal] {
            let mut a = new_access([1; 32], kind, 7);
            a.org.members = [Role::Owner, Role::Admin, Role::Member, Role::Guest]
                .into_iter()
                .enumerate()
                .map(|(i, role)| Member { key: [i as u8 + 1; 32], role, since: i as u64 })
                .collect();
            a.teams = vec![Team { id: 3, name: b"design".to_vec(), people: vec![[2; 32]] }];
            let places = [Where::Everything, Where::Service(Service::Git), Where::Thing(Service::Photos, [5; 32]),
                Where::Service(Service::Movies), Where::Service(Service::Files)];
            a.grants = [Rung::Read, Rung::Comment, Rung::Write, Rung::Manage, Rung::Owner]
                .into_iter()
                .zip(places)
                .map(|(rung, at)| Grant { who: if rung == Rung::Read { Who::Team(3) } else { Who::Person([2; 32]) }, rung, at })
                .collect();
            a.keys = places.iter().enumerate().map(|(i, at)| KeySet { at: *at, epoch: i as u64 + 1 }).collect();
            (a.next_epoch, a.next_team, a.org.epoch, a.closed) = (9, 4, 2, kind == Kind::Work);
            let s = &mut a.org.settings;
            (s.storage, s.leaving, s.removers) = if kind == Kind::Work {
                (StorageMode::Shared, Leaving::Go, Removers::Owners)
            } else {
                (StorageMode::Owners, Leaving::Stay, Removers::OwnersAndAdmins)
            };
            let kept = crate::snapshot::to_json(&a);
            let back = crate::snapshot::from_json(&kept).expect("a snapshot reads back");
            assert_eq!(crate::snapshot::to_json(&back), kept);
        }
    }

    #[test]
    fn a_snapshot_keeps_what_is_hidden() {
        let mut a = commonty_accounts_core::access::new_access([1; 32], commonty_accounts_core::access::Kind::Work, 0);
        a.org.settings.hidden = 0b100;
        let v = crate::snapshot::to_json(&a);
        assert_eq!(crate::snapshot::from_json(&v).unwrap().org.settings.hidden, 0b100);
        // from before hidden apps: none hidden
        let mut old = v.clone();
        old.as_object_mut().unwrap().remove("hidden");
        assert_eq!(crate::snapshot::from_json(&old).unwrap().org.settings.hidden, 0);
        let mut bad = v;
        bad["hidden"] = json!(255);
        assert!(crate::snapshot::from_json(&bad).is_none());
    }
}

#[cfg(test)]
mod placed {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    // the Worker's word on a change's place holds for that record, at that
    // place, after that change, and by its names key only
    #[test]
    fn a_change_is_the_workers_only_with_its_signature_on_that_place() {
        let (owner, record, prev) = ([1; 32], [2; 32], [3; 32]);
        let names = SigningKey::from_bytes(&[4; 32]);
        let change = Change { record: hex::encode(record), index: 5, account: hex::encode([6; 32]), by: hex::encode([7; 32]),
            op: "{}".into(), names: 1, head: String::new(), at: 2, signature: hex::encode([8; 64]) };
        let head = stored_hash(&prev, &change, 9);
        let attest = hex::encode(names.sign(&attest_bytes(&owner, &record, 5, &head, &prev)).to_bytes());
        let good = Stored { change, names_at: 9, hash: hex::encode(head), attest };
        let key = names.verifying_key().to_bytes();
        assert!(placed_by(&owner, &record, &prev, &good, &key));
        let other = SigningKey::from_bytes(&[10; 32]).verifying_key().to_bytes();
        assert!(!placed_by(&owner, &record, &prev, &good, &other));
        assert!(!placed_by(&[0; 32], &record, &prev, &good, &key));
        assert!(!placed_by(&owner, &[0; 32], &prev, &good, &key));
        assert!(!placed_by(&owner, &record, &[0; 32], &good, &key));
        for bad in [
            Stored { hash: hex::encode([0; 32]), ..good.clone() },
            Stored { attest: String::new(), ..good.clone() },
            Stored { attest: hex::encode([0; 64]), ..good.clone() },
            Stored { names_at: 10, ..good.clone() },
        ] {
            assert!(!placed_by(&owner, &record, &prev, &bad, &key), "{bad:?}");
        }
    }
}
