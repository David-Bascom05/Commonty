// Access records (docs/design/accounts.md, The access record): each
// organisation's, and each person's who shares, an append-only chain of signed
// changes kept beside the names log. The Worker orders them and applies
// `accounts-core`'s `access::act`; every device and box replays the chain with
// `check_chain`, against the names log as it stood when each change came in,
// so the Worker can refuse or hold back a change, never make one.
//
// A record is named by a random id its creator picks: who knows the id can
// read the record (people who belong are told it, boxes get it with writes),
// and nobody else learns who is in it.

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
// one change's text, at most
pub const OP_MAX: usize = 2048;
// how far a change's own time may lag the Worker's; never ahead of it
pub const AT_SLACK: u64 = 300;
// changes one record takes in a day, take-backs aside (never refused), far
// above honest use
pub const DAY_CHANGES: usize = 10_000;
pub const DAY: u64 = 24 * 60 * 60;

// a take-back: never held up by any bound
pub fn takes_back(op: &Op) -> bool {
    matches!(op, Op::Ungrant(..) | Op::Remove(_) | Op::Leave | Op::Part(..) | Op::DropTeam(_))
}

// whether a record already took DAY_CHANGES changes, take-backs aside, in the
// day before `at` (by the changes' signed times)
pub fn day_full(changes: &[Stored], at: u64) -> bool {
    let from = at.saturating_sub(DAY);
    let mut n = 0;
    for s in changes.iter().rev() {
        if s.change.at < from {
            break;
        }
        match op_from(&s.change.op) {
            Ok(Parsed::Op(op)) if takes_back(&op) => {}
            _ => n += 1,
        }
    }
    n >= DAY_CHANGES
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
    if seen.names > names_at || names_at > names.len() as u64 {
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
        _ => None,
    }
}

pub fn service_name(s: Service) -> &'static str {
    match s {
        Service::Files => "files",
        Service::Git => "git",
        Service::Photos => "photos",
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
        }),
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

// One record being folded.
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
pub fn admit(
    owner: &Key,
    st: &State,
    chain: Option<&Chain>,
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
    match (chain, parsed) {
        (None, Parsed::Create(cr)) => {
            if c.index != 0 {
                return Err(Failure::Access("Index".into()));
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
            if c.index as usize != ch.changes.len() {
                return Err(Failure::Access("Index".into()));
            }
            if !takes_back(&op) && day_full(&ch.changes, c.at) {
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

// Every record the Worker keeps.
#[derive(Clone, Debug, Default)]
pub struct Book {
    pub chains: BTreeMap<Key, Chain>,
    // a person's or organisation's record
    pub whose: BTreeMap<Key, Key>,
}

impl Book {
    fn take(&mut self, id: Key, cr: Create, a: Access, s: Stored, head: [u8; 32]) {
        match self.chains.get_mut(&id) {
            Some(ch) => {
                ch.access = a;
                ch.head = head;
                ch.changes.push(s);
            }
            None => {
                self.whose.insert(cr.whose, id);
                self.chains.insert(
                    id,
                    Chain {
                        id,
                        create: cr,
                        access: a,
                        head,
                        changes: vec![s],
                    },
                );
            }
        }
    }

    // A new change from a device: checked whole first, so nothing about which
    // records exist is said to anyone who is not a member speaking.
    pub fn post(&mut self, owner: &Key, st: &State, names: &[Record], body: &[u8], now: u64) -> Result<Reply, Failure> {
        let c: Change = serde_json::from_slice(body).map_err(|_| bad())?;
        let id = hex32(&c.record).map_err(Failure::Malformed)?;
        let names_at = names.len() as u64;
        let ch = self.chains.get(&id);
        // never ahead of the Worker: the log records after it come later, so
        // every check after takes it as the Worker did
        if c.at > now || now - c.at > AT_SLACK {
            return Err(Failure::Access("Time".into()));
        }
        if let Some(last) = ch.and_then(|c| c.changes.last()) {
            if c.at < last.change.at || names_at < last.names_at {
                return Err(Failure::Access("Time".into()));
            }
        }
        place_ok(names, &c, names_at)?;
        let (cr, a) = admit(owner, st, ch, &c, c.at)?;
        if ch.is_none() && self.whose.contains_key(&cr.whose) {
            return Err(Failure::Access("Exists".into()));
        }
        let prev = ch.map(|c| c.head).unwrap_or([0; 32]);
        let head = stored_hash(&prev, &c, names_at);
        let s = Stored {
            change: c,
            names_at,
            hash: hex::encode(head),
        };
        let mut w = Writes::default();
        w.put.insert(
            format!("a:{}:{:020}", hex::encode(id), s.change.index),
            serde_json::to_string(&s).map_err(|_| bad())?,
        );
        let index = s.change.index;
        self.take(id, cr, a, s, head);
        let mut r = Reply::json(json!({ "index": index, "hash": hex::encode(head) }));
        r.writes = w;
        Ok(r)
    }

    // the whole record, to whoever knows its id
    pub fn get(&self, id: &str) -> Reply {
        let Ok(id) = hex32(id) else {
            return Reply::error(400, "a record is 64 hex digits");
        };
        match self.chains.get(&id) {
            Some(ch) => Reply::json(json!({ "record": hex::encode(id), "changes": ch.changes })),
            None => Reply::error(404, "no such record"),
        }
    }

    // the records an account belongs to, signed for by one of its ways
    pub fn mine(&self, owner: &Key, st: &State, body: &[u8], now: u64) -> Result<Reply, Failure> {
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
        if r.at.abs_diff(now) > 300 {
            return Err(Failure::SignIn(signin::SignInRefused::Replayed));
        }
        if !log::is_member(&st.names, &account)
            || signin::find(&st.signin, &account).is_none()
            || !signin::speaker_ok(&st.signin, &st.names, &account, &by)
        {
            return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
        }
        let list: Vec<Value> = self
            .chains
            .values()
            .filter(|ch| belongs(&ch.access, &account) || ch.create.whose == account)
            .map(|ch| {
                json!({
                    "record": hex::encode(ch.id),
                    "whose": hex::encode(ch.create.whose),
                    "kind": kind_name(ch.create.kind),
                })
            })
            .collect();
        Ok(Reply::json(json!(list)))
    }

    // the stored records, replayed against the names log as it stood when
    // each came in; `names` are the log's records
    pub fn restore(owner: &Key, names: &[Record], stored: Vec<(String, String)>) -> Result<Book, Failure> {
        let mut by_record: BTreeMap<Key, Vec<Stored>> = BTreeMap::new();
        for (k, v) in stored {
            let s: Stored = serde_json::from_str(&v).map_err(|_| Failure::Corrupt(u64::MAX))?;
            let id = k.strip_prefix("a:").and_then(|r| r.split(':').next()).ok_or(Failure::Corrupt(u64::MAX))?;
            by_record.entry(hex32(id).map_err(|_| Failure::Corrupt(u64::MAX))?).or_default().push(s);
        }
        let mut book = Book::default();
        for (id, mut changes) in by_record {
            changes.sort_by_key(|s| s.change.index);
            let ch = check_chain(owner, None, names, &id, &changes)?;
            book.whose.insert(ch.create.whose, id);
            book.chains.insert(id, ch);
        }
        Ok(book)
    }
}

// What a device or box runs on a record it fetched: every change checked
// whole, in order, each against the names log replayed up to where it came in.
// `names` is the log as `check_log` took it; with `admins` its signatures are
// checked again (the Worker's own stored log, taken already, passes None).
pub fn check_chain(
    owner: &Key,
    admins: Option<&[String]>,
    names: &[Record],
    id: &Key,
    changes: &[Stored],
) -> Result<Chain, Failure> {
    let mut st = State::new(*owner);
    let mut applied = 0u64;
    let mut chain: Option<Chain> = None;
    let mut prev_at = 0;
    for (i, s) in changes.iter().enumerate() {
        let i = i as u64;
        if s.change.index != i || hex32(&s.change.record).ok() != Some(*id) || s.change.at < prev_at {
            return Err(Failure::Corrupt(i));
        }
        place_ok(names, &s.change, s.names_at).map_err(|_| Failure::Corrupt(i))?;
        if s.names_at > names.len() as u64 || s.names_at < applied {
            return Err(Failure::Corrupt(i));
        }
        while applied < s.names_at {
            let r = &names[applied as usize];
            let kind = LogKind::from_path(&r.signed.action).ok_or(Failure::Corrupt(applied))?;
            let p = crate::wire::to_entry(owner, kind, &r.signed, r.at).map_err(Failure::Malformed)?;
            if let Some(admins) = admins {
                if !crate::wire::verify(owner, admins, &p) {
                    return Err(Failure::BadSignature);
                }
            }
            st.apply_at(&p.act, &p.by, applied)?;
            applied += 1;
        }
        let (cr, a) = admit(owner, &st, chain.as_ref(), &s.change, s.change.at)?;
        let prev = chain.as_ref().map(|c| c.head).unwrap_or([0; 32]);
        let head = stored_hash(&prev, &s.change, s.names_at);
        if hex::encode(head) != s.hash {
            return Err(Failure::Corrupt(i));
        }
        prev_at = s.change.at;
        match chain.as_mut() {
            Some(c) => {
                c.access = a;
                c.head = head;
                c.changes.push(s.clone());
            }
            None => {
                chain = Some(Chain {
                    id: *id,
                    create: cr,
                    access: a,
                    head,
                    changes: vec![s.clone()],
                })
            }
        }
    }
    chain.ok_or(Failure::Corrupt(0))
}
