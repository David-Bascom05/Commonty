// Access records (docs/design/accounts.md, The access record): each
// organisation's, and each person's who shares, an append-only chain of signed
// changes kept beside the names log. The Worker orders them and applies
// `accounts-core`'s `access::act`; every device and box replays the chain with
// `check_chain`, against the names log as it stood when each change came in,
// so the Worker can refuse or hold back a change, never make one.
//
// Each organisation and person has one record, its id made from whose it
// is; only the people it reaches now read it, a page at a time.


use crate::state::{Failure, State};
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
#[doc(hidden)]
pub fn place_ok(names: &[Record], c: &Change, names_at: u64) -> Result<(), Failure> {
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

pub fn kind_name(k: Kind) -> &'static str {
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

#[doc(hidden)]
pub fn bad() -> Failure {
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

#[doc(hidden)]
pub fn refused(r: access::Refused) -> Failure {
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
    #[doc(hidden)]
    pub fn new(id: Key, create: Create, access: Access) -> Held {
        Held { id, create, access, head: [0; 32], len: 0, last_at: 0, last_names_at: 0, recent: Vec::new(), lasting: 0, quarantined: false }
    }

    // a change taken: the record after it
    #[doc(hidden)]
    pub fn took(&mut self, access: Access, s: &Stored, head: [u8; 32]) {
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

    pub fn snapshot(&self) -> String {
        json!({
            "id": hex::encode(self.id), "kind": kind_name(self.create.kind), "whose": hex::encode(self.create.whose),
            "access": crate::snapshot::to_json(&self.access), "head": hex::encode(self.head), "len": self.len,
            "lastAt": self.last_at, "lastNamesAt": self.last_names_at,
            "recent": self.recent.iter().map(|(t, b)| json!([t, b])).collect::<Vec<_>>(), "lasting": self.lasting,
        })
        .to_string()
    }

    pub fn from_snapshot(v: &Value) -> Option<Held> {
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
#[doc(hidden)]
pub fn change_power(op: &Parsed) -> signin::Power {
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

#[doc(hidden)]
pub fn stored_hash(prev: &[u8; 32], s: &Change, names_at: u64) -> [u8; 32] {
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
