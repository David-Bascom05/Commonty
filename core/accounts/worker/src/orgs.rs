// Access records (docs/design/accounts.md, The access record): each
// organisation's, and each person's who shares, an append-only chain of signed
// changes kept beside the names log. The Worker orders them and applies
// `accounts-core`'s `access::act`; every device and box replays the chain with
// `check_chain`, against the names log as it stood when each change came in,
// so the Worker can refuse or hold back a change, never make one.
//
// Each organisation and person has one record, its id made from whose it
// is; only the people it reaches now read it, a page at a time.

pub use commonty_accounts_wire::orgs::*;

use crate::service::{Failure, Reply, State, Writes};
use crate::wire::{hex32, Malformed, Record};
use commonty_accounts_core::access::{
    self, belongs, new_access, Access, Kind, Who,
};
use commonty_accounts_core::log::{self, Key};
use commonty_accounts_core::signin;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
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

fn kind_from(s: &str) -> Option<Kind> {
    match s {
        "family" => Some(Kind::Family),
        "work" => Some(Kind::Work),
        "personal" => Some(Kind::Personal),
        _ => None,
    }
}
