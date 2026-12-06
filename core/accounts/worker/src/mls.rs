// MLS messages for the access records' key sets (docs/design/accounts.md,
// Keys follow grants): each key set is one MLS group, and the Worker only
// keeps and orders its messages. It never parses them and links no MLS code:
// a group's log is opaque bundles, appended one at a time by a way of an
// account that holds the set (in the newest record it keeps), each at the
// position its sender expects, so two commits for one epoch never both land.
// Devices check every commit themselves (commonty-accounts-keys); the Worker
// can refuse or delay, never forge.
//
// Beside the logs, each way's KeyPackages: published by the way itself,
// taken one at a time by any member of the fleet adding it to a group. A
// way's last-resort package is never taken away, so a device is always
// addable.

use crate::orgs::Book;

// the routes answer once the app opens organisations with the key ring
pub const ROUTES: bool = cfg!(not(target_arch = "wasm32"));
use crate::service::{Failure, Reply, State, Writes};
use crate::wire::{hex32, Malformed};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use commonty_accounts_core::access::{keys_for, same_where, svc_index, Where};
use commonty_accounts_core::log::{self, Key};
use commonty_accounts_core::signin;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const MLS_DOMAIN: &[u8] = b"commonty mls v1\n";
pub const GROUP_DOMAIN: &[u8] = b"commonty mls group v1\n";
// one KeyPackage, and how many a way keeps published besides its last resort
pub const KP_MAX: usize = 2048;
pub const KPS_PER_WAY: usize = 16;
// one bundle (a commit, its Welcome, the keys message), stored in parts
pub const BUNDLE_MAX: usize = 1 << 20;
pub const PART: usize = 48 * 1024;
// a group's log: entries and bytes; compaction is later work
pub const GROUP_ENTRIES: usize = 4096;
pub const GROUP_BYTES: usize = 8 << 20;
// every group's bytes together, so the object's memory stays bounded
pub const ALL_BYTES: usize = 64 << 20;
pub const PAGE: usize = 64;
pub const TAKE_MAX: usize = 64;
pub const AT_SLACK: u64 = 300;

// a key set's place, as bytes: its service, and its thing for a thing's own
pub fn place_bytes(at: &Where) -> Vec<u8> {
    match at {
        Where::Everything => vec![0],
        Where::Service(s) => vec![1, svc_index(*s)],
        Where::Thing(s, t) => {
            let mut b = vec![2, svc_index(*s)];
            b.extend_from_slice(t);
            b
        }
    }
}

pub fn place_from(b: &[u8]) -> Option<Where> {
    let svc = |i: u8| match i {
        0 => Some(commonty_accounts_core::access::Service::Files),
        1 => Some(commonty_accounts_core::access::Service::Git),
        2 => Some(commonty_accounts_core::access::Service::Photos),
        _ => None,
    };
    match b {
        [0] => Some(Where::Everything),
        [1, s] => Some(Where::Service(svc(*s)?)),
        [2, s, rest @ ..] if rest.len() == 32 => {
            let mut t = [0u8; 32];
            t.copy_from_slice(rest);
            Some(Where::Thing(svc(*s)?, t))
        }
        _ => None,
    }
}

// a set's group: named by its record and place, so the Worker can tell who
// holds it without reading anything MLS
pub fn group_id(record: &Key, at: &Where) -> Key {
    let mut h = Sha256::new();
    h.update(GROUP_DOMAIN);
    h.update(record);
    h.update(place_bytes(at));
    h.finalize().into()
}

// what a way signs for one request: its verb, who, when, and what it carries
pub fn request_bytes(owner: &Key, verb: &str, account: &Key, by: &Key, at: u64, payload: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(MLS_DOMAIN.len() + 32 * 4 + 8 + 16);
    b.extend_from_slice(MLS_DOMAIN);
    b.extend_from_slice(owner);
    b.extend_from_slice(verb.as_bytes());
    b.push(0);
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&at.to_be_bytes());
    b.extend_from_slice(&Sha256::digest(payload));
    b
}

pub fn publish_payload(kps: &[Vec<u8>], last: Option<&[u8]>) -> Vec<u8> {
    let mut b = Vec::new();
    for k in kps {
        b.extend_from_slice(&Sha256::digest(k));
    }
    b.push(last.is_some() as u8);
    if let Some(l) = last {
        b.extend_from_slice(&Sha256::digest(l));
    }
    b
}

pub fn take_payload(ways: &[Key]) -> Vec<u8> {
    ways.concat()
}

pub fn post_payload(record: &Key, place: &[u8], after: u64, bundle: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(32 + place.len() + 8 + 32 + 1);
    b.extend_from_slice(record);
    b.push(place.len() as u8);
    b.extend_from_slice(place);
    b.extend_from_slice(&after.to_be_bytes());
    b.extend_from_slice(&Sha256::digest(bundle));
    b
}

// Every signed request's head.
#[derive(Deserialize)]
struct Signed<T> {
    account: String,
    by: String,
    at: u64,
    signature: String,
    #[serde(flatten)]
    body: T,
}

#[derive(Deserialize)]
struct Publish {
    kps: Vec<String>,
    last: Option<String>,
}

#[derive(Deserialize)]
struct Take {
    ways: Vec<String>,
}

#[derive(Deserialize)]
struct Post {
    record: String,
    place: String,
    after: u64,
    bundle: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
struct Packages {
    kps: Vec<String>,
    last: Option<String>,
}

fn bad() -> Failure {
    Failure::Malformed(Malformed::Json)
}

fn unb64(s: &str, max: usize) -> Result<Vec<u8>, Failure> {
    if s.len() > max.div_ceil(3) * 4 + 4 {
        return Err(bad());
    }
    let b = B64.decode(s).map_err(|_| bad())?;
    if b.len() > max {
        return Err(bad());
    }
    Ok(b)
}

// the way's signature over the request, and that it speaks for its account now
fn checked<T>(owner: &Key, st: &State, verb: &str, r: &Signed<T>, payload: &[u8], now: u64) -> Result<Key, Failure> {
    let account = hex32(&r.account).map_err(Failure::Malformed)?;
    let by = hex32(&r.by).map_err(Failure::Malformed)?;
    let mut sig = [0u8; 64];
    hex::decode_to_slice(&r.signature, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
    let key = VerifyingKey::from_bytes(&by).map_err(|_| Failure::BadSignature)?;
    key.verify_strict(&request_bytes(owner, verb, &account, &by, r.at, payload), &Signature::from_bytes(&sig))
        .map_err(|_| Failure::BadSignature)?;
    if r.at.abs_diff(now) > AT_SLACK {
        return Err(Failure::SignIn(signin::SignInRefused::Replayed));
    }
    let Some(i) = signin::find(&st.signin, &account) else {
        return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
    };
    if !log::is_member(&st.names, &account) || !signin::listed(&st.signin.accounts[i].ways, &by) {
        return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
    }
    Ok(account)
}

// a listed way of a member, now
fn way_listed(st: &State, way: &Key) -> bool {
    st.signin
        .accounts
        .iter()
        .any(|w| signin::listed(&w.ways, way) && log::is_member(&st.names, &w.account))
}

#[derive(Clone, Debug, Default)]
pub struct Store {
    packages: BTreeMap<Key, Packages>,
    // each group's bundles, base64, in order
    logs: BTreeMap<Key, Vec<String>>,
    bytes: BTreeMap<Key, usize>,
    all: usize,
    // stored parts not yet put together (restore_one, settle)
    pending: BTreeMap<String, String>,
}

fn part_key(group: &Key, seq: u64, part: usize) -> String {
    format!("l:{}:{seq:020}:{part:04}", hex::encode(group))
}

impl Store {
    // one stored key and value, at start: true if it was this store's
    pub fn restore_one(&mut self, k: &str, v: &str) -> Result<bool, Failure> {
        let corrupt = || Failure::Corrupt(u64::MAX);
        if let Some(way) = k.strip_prefix("k:") {
            let p: Packages = serde_json::from_str(v).map_err(|_| corrupt())?;
            self.packages.insert(hex32(way).map_err(|_| corrupt())?, p);
            return Ok(true);
        }
        if !k.starts_with("l:") {
            return Ok(false);
        }
        self.pending.insert(k.to_string(), v.to_string());
        Ok(true)
    }

    // the logs' parts restored, put together in key order (storage may list
    // them in any order)
    fn settle(&mut self) -> Result<(), Failure> {
        let corrupt = || Failure::Corrupt(u64::MAX);
        for (k, v) in std::mem::take(&mut self.pending) {
            let mut it = k[2..].split(':');
            let (Some(g), Some(seq), Some(part)) = (it.next(), it.next(), it.next()) else {
                return Err(corrupt());
            };
            let g = hex32(g).map_err(|_| corrupt())?;
            let seq: usize = seq.parse().map_err(|_| corrupt())?;
            let part: usize = part.parse().map_err(|_| corrupt())?;
            let log = self.logs.entry(g).or_default();
            if seq == log.len() && part == 0 {
                log.push(v.clone());
            } else if seq + 1 == log.len() && part > 0 {
                log[seq].push_str(&v);
            } else {
                return Err(corrupt());
            }
            *self.bytes.entry(g).or_default() += v.len();
            self.all += v.len();
        }
        Ok(())
    }

    // `rest`: the path after /v1/mls/
    #[allow(clippy::too_many_arguments)]
    pub fn handle(
        &mut self,
        owner: &Key,
        st: &State,
        book: &Book,
        method: &str,
        rest: &str,
        query: Option<&str>,
        body: &[u8],
        now: u64,
    ) -> Reply {
        let got = |r: Result<Reply, Failure>| r.unwrap_or_else(|f| Reply::error(f.status(), &f.message()));
        if let Err(f) = self.settle() {
            return got(Err(f));
        }
        match (method, rest) {
            ("POST", "keypackages") => got(self.publish(owner, st, body, now)),
            ("POST", "keypackages/take") => got(self.take(owner, st, body, now)),
            ("POST", "post") => got(self.post(owner, st, book, body, now)),
            ("GET", _) if rest.starts_with("log/") => self.read(&rest[4..], query),
            _ => Reply::error(404, "not found"),
        }
    }

    fn publish(&mut self, owner: &Key, st: &State, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let r: Signed<Publish> = serde_json::from_slice(body).map_err(|_| bad())?;
        if r.body.kps.len() > KPS_PER_WAY {
            return Err(bad());
        }
        let kps = r.body.kps.iter().map(|k| unb64(k, KP_MAX)).collect::<Result<Vec<_>, _>>()?;
        let last = r.body.last.as_deref().map(|k| unb64(k, KP_MAX)).transpose()?;
        if kps.iter().any(|k| k.is_empty()) || last.as_ref().is_some_and(|k| k.is_empty()) {
            return Err(bad());
        }
        checked(owner, st, "publish", &r, &publish_payload(&kps, last.as_deref()), now)?;
        let way = hex32(&r.by).map_err(Failure::Malformed)?;
        let p = self.packages.entry(way).or_default();
        for k in &r.body.kps {
            if p.kps.len() >= KPS_PER_WAY {
                break;
            }
            p.kps.push(k.clone());
        }
        if r.body.last.is_some() {
            p.last = r.body.last;
        }
        let mut reply = Reply::json(json!({ "count": p.kps.len(), "last": p.last.is_some() }));
        reply.writes.put.insert(format!("k:{}", hex::encode(way)), serde_json::to_string(&p).map_err(|_| bad())?);
        Ok(reply)
    }

    // one package for each way asked, the oldest first, else its last resort;
    // only ways listed now
    fn take(&mut self, owner: &Key, st: &State, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let r: Signed<Take> = serde_json::from_slice(body).map_err(|_| bad())?;
        if r.body.ways.len() > TAKE_MAX {
            return Err(bad());
        }
        let ways = r.body.ways.iter().map(|w| hex32(w).map_err(Failure::Malformed)).collect::<Result<Vec<_>, _>>()?;
        checked(owner, st, "take", &r, &take_payload(&ways), now)?;
        let mut w = Writes::default();
        let mut out = Vec::new();
        for way in ways {
            if !way_listed(st, &way) {
                continue;
            }
            let Some(p) = self.packages.get_mut(&way) else {
                continue;
            };
            let kp = if p.kps.is_empty() { p.last.clone() } else { Some(p.kps.remove(0)) };
            if let Some(kp) = kp {
                out.push(json!({ "way": hex::encode(way), "kp": kp }));
                w.put.insert(format!("k:{}", hex::encode(way)), serde_json::to_string(&p).map_err(|_| bad())?);
            }
        }
        let mut reply = Reply::json(json!(out));
        reply.writes = w;
        Ok(reply)
    }

    // one bundle appended to a set's group, by a way of an account holding
    // the set in the newest record, at the place its sender expects
    fn post(&mut self, owner: &Key, st: &State, book: &Book, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let r: Signed<Post> = serde_json::from_slice(body).map_err(|_| bad())?;
        let bundle = unb64(&r.body.bundle, BUNDLE_MAX)?;
        let record = hex32(&r.body.record).map_err(Failure::Malformed)?;
        let place = hex::decode(&r.body.place).map_err(|_| bad())?;
        let at = place_from(&place).ok_or_else(bad)?;
        let account = checked(owner, st, "post", &r, &post_payload(&record, &place, r.body.after, &bundle), now)?;
        let ch = book.chains.get(&record).ok_or_else(|| Failure::Access("NotHolder".into()))?;
        if !keys_for(&ch.access, &account).iter().any(|k| same_where(&k.at, &at)) {
            return Err(Failure::Access("NotHolder".into()));
        }
        let g = group_id(&record, &at);
        let log = self.logs.entry(g).or_default();
        if r.body.after != log.len() as u64 {
            let mut e = Reply::error(409, "refused: Behind");
            e.body = json!({ "error": "refused: Behind", "count": log.len() }).to_string();
            return Ok(e);
        }
        let size = r.body.bundle.len();
        let used = self.bytes.get(&g).copied().unwrap_or(0);
        if log.len() >= GROUP_ENTRIES || used + size > GROUP_BYTES || self.all + size > ALL_BYTES {
            return Err(Failure::Access("Full".into()));
        }
        let seq = log.len() as u64;
        let mut w = Writes::default();
        // base64 is ASCII, so any byte offset is a char boundary
        let parts = r.body.bundle.as_bytes().chunks(PART);
        for (i, p) in parts.enumerate() {
            w.put.insert(part_key(&g, seq, i), String::from_utf8_lossy(p).into_owned());
        }
        log.push(r.body.bundle);
        *self.bytes.entry(g).or_default() += size;
        self.all += size;
        let mut reply = Reply::json(json!({ "seq": seq }));
        reply.writes = w;
        Ok(reply)
    }

    // a group's bundles from `from`, to whoever knows its id
    fn read(&self, group: &str, query: Option<&str>) -> Reply {
        let Ok(g) = hex32(group) else {
            return Reply::error(400, "a group is 64 hex digits");
        };
        let mut from = 0usize;
        for pair in query.unwrap_or("").split('&') {
            if let Some(("from", v)) = pair.split_once('=') {
                from = v.parse().unwrap_or(0);
            }
        }
        let empty = Vec::new();
        let log = self.logs.get(&g).unwrap_or(&empty);
        let page: Vec<&String> = log.iter().skip(from).take(PAGE).collect();
        let v: Value = json!({ "count": log.len(), "from": from, "bundles": page });
        Reply::json(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_round_trip() {
        use commonty_accounts_core::access::Service;
        for w in [Where::Service(Service::Git), Where::Thing(Service::Photos, [7; 32]), Where::Everything] {
            assert_eq!(place_from(&place_bytes(&w)), Some(w));
        }
        assert_eq!(place_from(&[1, 9]), None);
        assert_eq!(place_from(&[2, 0, 1]), None);
        assert_ne!(group_id(&[1; 32], &Where::Service(Service::Git)), group_id(&[1; 32], &Where::Service(Service::Files)));
    }

    #[test]
    fn a_log_restores_in_parts() {
        let mut s = Store::default();
        let g = [3u8; 32];
        let big = "A".repeat(PART * 2 + 10);
        // in any order
        assert!(s.restore_one(&part_key(&g, 1, 0), "B").unwrap());
        for (i, p) in big.as_bytes().chunks(PART).enumerate().rev() {
            assert!(s.restore_one(&part_key(&g, 0, i), std::str::from_utf8(p).unwrap()).unwrap());
        }
        assert!(!s.restore_one("a:x", "").unwrap());
        s.settle().unwrap();
        assert_eq!(s.logs[&g], vec![big, "B".to_string()]);
        // a part out of place is corruption
        assert!(s.restore_one(&part_key(&g, 3, 0), "C").unwrap());
        assert!(s.settle().is_err());
    }
}
