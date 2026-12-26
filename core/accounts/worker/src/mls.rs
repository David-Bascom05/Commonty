// MLS messages for the access records' key sets (docs/design/accounts.md,
// Keys follow grants): each key set is one MLS group, and the Worker only
// keeps and orders its messages. It links no MLS code: it checks a bundle's
// shape (its parts are MLS messages of this group, of the right kinds) and
// nothing of what they say. A bundle is appended by a way of an account that
// holds the set in the newest record it keeps, at the position its sender
// expects, so two commits for one epoch never both land. Devices check every
// commit themselves (commonty-accounts-keys); the Worker can refuse or delay,
// never forge.
//
// Bounded per way and per account, so one holder's junk never blocks
// another's commit, nor a revoked device its own account's removal: each
// way's bytes kept in a group, and an account's bytes in every group
// (counted for the account that posted, until the entry leaves the window,
// whatever becomes of its way), and posts an hour per way and per account.
// A small bundle without a Welcome (what a commit that removes a leaf is) has
// budgets of its own, per way and per account, and nothing else refuses it:
// not the object's memory, which others' junk could fill, so a removal by
// any way within its own small budget always lands. The object's memory is
// still bounded: other bundles stop short of ALL_BYTES by a reserve, and
// small ones are at most `small_account` per account of the fleet. A group keeps its newest GROUP_KEEP bundles; older ones go. A device
// that far behind, or a joiner whose Welcome went, says so (`behind`) and is
// removed and added again by the next holder who commits.
//
// Beside the logs, each way's KeyPackages: published by the way itself,
// taken one at a time by a holder of a set adding that way to it (the way's
// account must hold the set too), a bounded number an hour. A way's
// last-resort package is never taken away, so a device is always addable.

use crate::orgs::Book;

// the routes answer: the app opens organisations with the key ring
pub const ROUTES: bool = true;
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
// the newest bundles a group keeps
pub const GROUP_KEEP: usize = 1024;
// a bundle this small, without a Welcome, counts against the small budgets
pub const SMALL: usize = 256 << 10;
// packages one account takes an hour
pub const TAKES_AN_HOUR: u32 = 512;
// every group's bytes together, well inside a Durable Object's 128 MB
pub const ALL_BYTES: usize = 48 << 20;

// The bounds on what the logs keep, Limits::default() on Cloudflare; tests
// make them small.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    // one way's bytes in one group, and an account's in every group
    pub way_bytes: usize,
    pub account_bytes: usize,
    // small bundles: one way's and one account's, in every group
    pub small_way: usize,
    pub small_account: usize,
    // every group's bytes together, and the part of it only small bundles
    // use (they are not refused for it)
    pub all: usize,
    pub reserve: usize,
    // posts to one group an hour, per way and per account
    pub posts_way: u32,
    pub posts_account: u32,
    // a group's newest entries, never evicted to make room
    pub need_keep: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            way_bytes: 2 << 20,
            account_bytes: 4 << 20,
            small_way: 2 << 20,
            small_account: 4 << 20,
            all: ALL_BYTES,
            reserve: 12 << 20,
            posts_way: 120,
            posts_account: 480,
            need_keep: 64,
        }
    }
}
pub const PAGE: usize = 64;
pub const TAKE_MAX: usize = 64;
pub const AT_SLACK: u64 = 300;
pub const HOUR: u64 = 3600;
// MLS's framing (RFC 9420, 6): version mls10, and the wire formats used
const MLS10: u16 = 1;
const PRIVATE: u16 = 2;
const WELCOME: u16 = 3;
const SUITE: u16 = 1;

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
        3 => Some(commonty_accounts_core::access::Service::Movies),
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

pub fn take_payload(record: &Key, place: &[u8], ways: &[Key]) -> Vec<u8> {
    let mut b = record.to_vec();
    b.push(place.len() as u8);
    b.extend_from_slice(place);
    b.extend_from_slice(&ways.concat());
    b
}

pub fn behind_payload(record: &Key, place: &[u8]) -> Vec<u8> {
    let mut b = record.to_vec();
    b.push(place.len() as u8);
    b.extend_from_slice(place);
    b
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
    record: String,
    place: String,
    ways: Vec<String>,
}

#[derive(Deserialize)]
struct Behind {
    record: String,
    place: String,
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
#[allow(clippy::too_many_arguments)]
fn checked<T>(owner: &Key, st: &State, holds: &[crate::held::Held], verb: &str, r: &Signed<T>, payload: &[u8], now: u64) -> Result<Key, Failure> {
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
    let power = match verb {
        "post" | "take" => signin::Power::Grant,
        _ => signin::Power::Use,
    };
    crate::held::permits(st, holds.iter(), &account, &by, power)?;
    Ok(account)
}

// an MLS variable-length integer (RFC 9420, 2.1.2): (its value, its length)
fn varint(b: &[u8]) -> Option<(usize, usize)> {
    let first = *b.first()?;
    let len = match first >> 6 {
        0 => 1,
        1 => 2,
        2 => 4,
        _ => return None,
    };
    let mut v = (first & 0x3f) as usize;
    for i in 1..len {
        v = (v << 8) | *b.get(i)? as usize;
    }
    Some((v, len))
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]))
}

// what an MLS PrivateMessage says in the clear (RFC 9420, 6.3): its epoch
// and its authenticated data, where commonty-accounts-keys puts the commit's
// tag (keys::wire::Tag): the record's length first, the log position it was
// posted at in bytes 32 to 40. Not authenticated until a member opens it.
pub fn private_head(b: &[u8]) -> Option<(u64, &[u8])> {
    let (n, l) = varint(b.get(4..)?)?;
    let at = 4 + l + n;
    let epoch = u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?);
    let (m, l2) = varint(b.get(at + 9..)?)?;
    let aad = b.get(at + 9 + l2..at + 9 + l2 + m)?;
    Some((epoch, aad))
}

pub const TAG_LEN: usize = 41;

// the claimed epoch, record place, names log place and log position of a
// bundle's commit
fn commit_header(bundle: &str) -> Option<(u64, u64, u64, u64)> {
    let raw = B64.decode(bundle).ok()?;
    let s = serde_json::from_slice::<BundleShape>(&raw).ok()?;
    let c = B64.decode(&s.c).ok()?;
    let (epoch, aad) = private_head(&c)?;
    if aad.len() != TAG_LEN {
        return None;
    }
    let n = |i: usize| aad.get(i..i + 8).and_then(|x| x.try_into().ok()).map(u64::from_be_bytes);
    Some((epoch, n(0)?, n(8)?, n(32)?))
}

// an MLS PrivateMessage of the group `g`
fn private_of(b: &[u8], g: &Key) -> bool {
    if u16_at(b, 0) != Some(MLS10) || u16_at(b, 2) != Some(PRIVATE) {
        return false;
    }
    match varint(&b[4..]) {
        Some((n, l)) => n == 32 && b.get(4 + l..4 + l + 32) == Some(&g[..]) && b.len() > 4 + l + 32 + 8,
        None => false,
    }
}

// the same, of a stored entry's base64
fn bundle_welcomes_b64(b: &str) -> bool {
    !b.is_empty() && B64.decode(b).is_ok_and(|raw| bundle_welcomes(&raw))
}

// whether a bundle carries a Welcome
fn bundle_welcomes(b: &[u8]) -> bool {
    serde_json::from_slice::<BundleShape>(b).map_or(true, |s| s.w.is_some())
}

fn welcome_ok(b: &[u8]) -> bool {
    u16_at(b, 0) == Some(MLS10) && u16_at(b, 2) == Some(WELCOME) && u16_at(b, 4) == Some(SUITE)
}

#[derive(Deserialize)]
struct BundleShape {
    c: String,
    #[serde(default)]
    w: Option<String>,
    k: String,
}

// a bundle as commonty-accounts-keys writes it: JSON of base64 parts, the
// commit and keys message private messages of this group, the Welcome one
fn bundle_ok(b: &[u8], g: &Key) -> bool {
    let Ok(s) = serde_json::from_slice::<BundleShape>(b) else {
        return false;
    };
    let dec = |x: &str| B64.decode(x).ok();
    let (Some(c), Some(k)) = (dec(&s.c), dec(&s.k)) else {
        return false;
    };
    let w = match s.w.as_deref().map(dec) {
        Some(None) => return false,
        Some(Some(w)) => welcome_ok(&w),
        None => true,
    };
    w && private_of(&c, g) && private_of(&k, g)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Entry {
    // the way that posted it, hex
    a: String,
    // the bundle, base64
    b: String,
    // the account the way spoke for then, hex
    #[serde(default)]
    o: String,
    // counted against the small budgets
    #[serde(default)]
    s: bool,
}

#[derive(Clone, Debug, Default)]
struct Log {
    // the sequence number of the first bundle kept
    base: u64,
    entries: std::collections::VecDeque<Entry>,
    // per way: bytes kept
    bytes: BTreeMap<String, usize>,
    // ways that said they are too far behind, to be removed and added
    // again, each with the accounts that took a package of it since
    behind: BTreeMap<Key, std::collections::BTreeSet<Key>>,
}

#[derive(Clone, Debug, Default)]
pub struct Store {
    packages: BTreeMap<Key, Packages>,
    logs: BTreeMap<Key, Log>,
    all: usize,
    // per account: bytes kept in every group; per way and per account, of
    // small bundles
    acct_all: BTreeMap<String, usize>,
    way_small: BTreeMap<String, usize>,
    acct_small: BTreeMap<String, usize>,
    // GROUP_KEEP and the limits, but for tests
    keep: Option<usize>,
    limits: Option<Limits>,
    // stored parts not yet put together (restore_one, settle)
    pending: BTreeMap<String, String>,
    // (account, what) -> (hour, count): posts per group and takes; kept in
    // memory only, so a restart forgets them
    rate: BTreeMap<(Key, Key), (u64, u32)>,
}

fn behind_key(group: &Key, way: &Key) -> String {
    format!("b:{}:{}", hex::encode(group), hex::encode(way))
}

fn part_key(group: &Key, seq: u64, part: usize) -> String {
    format!("l:{}:{seq:020}:{part:04}", hex::encode(group))
}

fn parts(len: usize) -> usize {
    len.div_ceil(PART).max(1)
}

fn entry_size(e: &Entry) -> usize {
    e.a.len() + e.b.len()
}

impl Store {
    // an expired account's way: its key packages go from memory (closing.rs;
    // the caller deletes `k:<way>`)
    pub fn forget_way(&mut self, way: &Key) {
        self.packages.remove(way);
    }

    #[doc(hidden)]
    pub fn set_group_keep(&mut self, n: usize) {
        self.keep = Some(n);
    }

    // the position after a group's newest bundle: no key's generation is past it
    pub fn log_end(&self, group: &Key) -> u64 {
        self.logs.get(group).map_or(0, |l| l.base.saturating_add(l.entries.len() as u64))
    }

    #[doc(hidden)]
    pub fn bytes(&self) -> usize {
        self.all
    }

    #[doc(hidden)]
    pub fn set_limits(&mut self, l: Limits) {
        self.limits = Some(l);
    }

    // an entry's bytes counted in (or out of) the object's, its account's
    // and its way's budgets; its group's per-way count is the caller's
    fn count(&mut self, e: &Entry, add: bool) {
        if e.b.is_empty() {
            return;
        }
        let n = entry_size(e);
        let f = |m: &mut BTreeMap<String, usize>, k: &str| {
            let v = m.entry(k.to_string()).or_default();
            *v = if add { *v + n } else { v.saturating_sub(n) };
            if *v == 0 {
                m.remove(k);
            }
        };
        if e.s {
            f(&mut self.way_small, &e.a);
            f(&mut self.acct_small, &e.o);
        } else {
            f(&mut self.acct_all, &e.o);
        }
        self.all = if add { self.all + n } else { self.all.saturating_sub(n) };
    }

    // one stored key and value, at start: true if it was this store's
    pub fn restore_one(&mut self, k: &str, v: &str) -> Result<bool, Failure> {
        let corrupt = || Failure::Corrupt(u64::MAX);
        if let Some(way) = k.strip_prefix("k:") {
            let p: Packages = serde_json::from_str(v).map_err(|_| corrupt())?;
            self.packages.insert(hex32(way).map_err(|_| corrupt())?, p);
            return Ok(true);
        }
        if let Some((g, way)) = k.strip_prefix("b:").and_then(|r| r.split_once(':')) {
            let (g, way) = (hex32(g).map_err(|_| corrupt())?, hex32(way).map_err(|_| corrupt())?);
            self.logs.entry(g).or_default().behind.entry(way).or_default();
            return Ok(true);
        }
        if !k.starts_with("l:") {
            return Ok(false);
        }
        self.pending.insert(k.to_string(), v.to_string());
        Ok(true)
    }

    // the logs' parts restored, put together in key order (storage may list
    // them in any order); each group's first kept bundle is its base
    fn settle(&mut self) -> Result<(), Failure> {
        let corrupt = || Failure::Corrupt(u64::MAX);
        let mut whole: BTreeMap<(Key, u64), String> = BTreeMap::new();
        let mut last: Option<(Key, u64, usize)> = None;
        for (k, v) in std::mem::take(&mut self.pending) {
            let mut it = k[2..].split(':');
            let (Some(g), Some(seq), Some(part)) = (it.next(), it.next(), it.next()) else {
                return Err(corrupt());
            };
            let g = hex32(g).map_err(|_| corrupt())?;
            let seq: u64 = seq.parse().map_err(|_| corrupt())?;
            let part: usize = part.parse().map_err(|_| corrupt())?;
            let next_part = match last {
                Some((lg, ls, lp)) if lg == g && ls == seq => lp + 1,
                _ => 0,
            };
            if part != next_part {
                return Err(corrupt());
            }
            whole.entry((g, seq)).or_default().push_str(&v);
            last = Some((g, seq, part));
        }
        for ((g, seq), text) in whole {
            let e: Entry = serde_json::from_str(&text).map_err(|_| corrupt())?;
            let log = self.logs.entry(g).or_default();
            if log.entries.is_empty() && log.base == 0 {
                log.base = seq;
            }
            if seq != log.base + log.entries.len() as u64 {
                return Err(corrupt());
            }
            if !e.s && !e.b.is_empty() {
                *log.bytes.entry(e.a.clone()).or_default() += entry_size(&e);
            }
            log.entries.push_back(e.clone());
            self.count(&e, true);
        }
        Ok(())
    }

    // Room for `need` more bytes under `ceiling`: the oldest entries of the
    // account using the most go, never a group's newest `need_keep` or its
    // newest Welcome, kept in place
    // as an evicted entry (`b` empty) so positions stay; a device that still
    // needed one asks to be added again (keys::ring). False when nothing is
    // left to evict.
    fn evict_for(&mut self, need: usize, ceiling: usize, need_keep: usize, w: &mut Writes) -> bool {
        let Some(plan) = self.eviction_plan(need, ceiling, need_keep) else {
            return false;
        };
        for (g, i) in plan {
            let Some(log) = self.logs.get_mut(&g) else { continue };
            let seq = log.base + i as u64;
            let old = log.entries[i].clone();
            let n = serde_json::to_string(&old).map_or(1, |t| parts(t.len()));
            if !old.s && !old.b.is_empty() {
                if let Some(b) = log.bytes.get_mut(&old.a) {
                    *b = b.saturating_sub(entry_size(&old));
                }
            }
            let tomb = Entry { a: old.a.clone(), b: String::new(), o: old.o.clone(), s: old.s };
            log.entries[i] = tomb.clone();
            for p in 1..n {
                w.delete.push(part_key(&g, seq, p));
            }
            w.put.insert(part_key(&g, seq, 0), serde_json::to_string(&tomb).unwrap_or_default());
            self.count(&old, false);
        }
        true
    }

    // the entries to evict for `need` more bytes under `ceiling`, worked out
    // before anything changes: None when not enough can go
    fn eviction_plan(&self, need: usize, ceiling: usize, need_keep: usize) -> Option<Vec<(Key, usize)>> {
        let mut usage: BTreeMap<String, usize> = BTreeMap::new();
        for (o, n) in self.acct_all.iter().chain(self.acct_small.iter()) {
            *usage.entry(o.clone()).or_default() += n;
        }
        let mut all = self.all;
        let mut plan: Vec<(Key, usize)> = Vec::new();
        let chosen: std::collections::BTreeSet<(Key, usize)> = std::collections::BTreeSet::new();
        let mut chosen = chosen;
        while all + need > ceiling {
            let mut by_use: Vec<(&String, &usize)> = usage.iter().collect();
            by_use.sort_by(|x, y| y.1.cmp(x.1));
            // the first account, by use, with an entry that is not its group's
            // newest `need_keep` or its newest Welcome
            let mut found = None;
            'accounts: for (o, _) in &by_use {
                for (g, log) in &self.logs {
                    let last = log.entries.len().saturating_sub(need_keep.max(1));
                    let welcome = log.entries.iter().rposition(|e| bundle_welcomes_b64(&e.b));
                    let hit = log.entries.iter().take(last).enumerate().position(|(j, e)| {
                        &e.o == *o && !e.b.is_empty() && Some(j) != welcome && !chosen.contains(&(*g, j))
                    });
                    if let Some(j) = hit {
                        found = Some((*g, j, entry_size(&log.entries[j]), (*o).clone()));
                        break 'accounts;
                    }
                }
            }
            let (g, j, n, o) = found?;
            chosen.insert((g, j));
            plan.push((g, j));
            all = all.saturating_sub(n);
            if let Some(u) = usage.get_mut(&o) {
                *u = u.saturating_sub(n);
            }
        }
        Some(plan)
    }

    // one more post to group `g` by `way` and its `account` this hour, if
    // both are under their limits
    fn spend_both(&mut self, way: &Key, account: &Key, g: &Key, l: Limits, now: u64) -> bool {
        let hour = now / HOUR;
        let used = |s: &Store, k: &Key| s.rate.get(&(*k, *g)).filter(|r| r.0 == hour).map_or(0, |r| r.1);
        if used(self, way) >= l.posts_way || used(self, account) >= l.posts_account {
            return false;
        }
        self.spend(way, g, u32::MAX, now) && self.spend(account, g, u32::MAX, now)
    }

    // one more of `what` by `who` (an account or a way) this hour, if under `max`
    fn spend(&mut self, who: &Key, what: &Key, max: u32, now: u64) -> bool {
        let hour = now / HOUR;
        let r = self.rate.entry((*who, *what)).or_insert((hour, 0));
        if r.0 != hour {
            *r = (hour, 0);
        }
        if r.1 >= max {
            return false;
        }
        r.1 += 1;
        true
    }

    // `rest`: the path after /v1/mls/
    #[allow(clippy::too_many_arguments)]
    pub fn handle(
        &mut self,
        owner: &Key,
        st: &State,
        holds: &[crate::held::Held],
        book: &Book,
        names_len: u64,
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
            ("POST", "keypackages") => got(self.publish(owner, st, holds, body, now)),
            ("POST", "keypackages/take") => got(self.take(owner, st, holds, book, body, now)),
            ("POST", "post") => got(self.post(owner, st, holds, book, names_len, body, now)),
            ("POST", "behind") => got(self.behind(owner, st, holds, book, body, now)),
            ("GET", _) if rest.starts_with("log/") => self.read(&rest[4..], query),
            _ => Reply::error(404, "not found"),
        }
    }

    fn publish(&mut self, owner: &Key, st: &State, holds: &[crate::held::Held], body: &[u8], now: u64) -> Result<Reply, Failure> {
        let r: Signed<Publish> = serde_json::from_slice(body).map_err(|_| bad())?;
        if r.body.kps.len() > KPS_PER_WAY {
            return Err(bad());
        }
        let kps = r.body.kps.iter().map(|k| unb64(k, KP_MAX)).collect::<Result<Vec<_>, _>>()?;
        let last = r.body.last.as_deref().map(|k| unb64(k, KP_MAX)).transpose()?;
        if kps.iter().any(|k| k.is_empty()) || last.as_ref().is_some_and(|k| k.is_empty()) {
            return Err(bad());
        }
        checked(owner, st, holds, "publish", &r, &publish_payload(&kps, last.as_deref()), now)?;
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

    // one package for each way asked, the oldest first, else its last resort:
    // asked by a holder of the set, for ways of accounts holding it too
    fn take(&mut self, owner: &Key, st: &State, holds: &[crate::held::Held], book: &Book, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let r: Signed<Take> = serde_json::from_slice(body).map_err(|_| bad())?;
        if r.body.ways.len() > TAKE_MAX {
            return Err(bad());
        }
        let record = hex32(&r.body.record).map_err(Failure::Malformed)?;
        let place = hex::decode(&r.body.place).map_err(|_| bad())?;
        let at = place_from(&place).ok_or_else(bad)?;
        let ways = r.body.ways.iter().map(|w| hex32(w).map_err(Failure::Malformed)).collect::<Result<Vec<_>, _>>()?;
        let account = checked(owner, st, holds, "take", &r, &take_payload(&record, &place, &ways), now)?;
        let ch = book.chains.get(&record).ok_or_else(|| Failure::Access("NotHolder".into()))?;
        let has_keys = |k: &Key| keys_for(&ch.access, k).iter().any(|s| same_where(&s.at, &at));
        if !has_keys(&account) {
            return Err(Failure::Access("NotHolder".into()));
        }
        let g = group_id(&record, &at);
        let mut w = Writes::default();
        let mut out = Vec::new();
        for way in ways {
            let holder = st.signin.accounts.iter().any(|a| {
                signin::listed(&a.ways, &way) && log::is_member(&st.names, &a.account) && has_keys(&a.account)
                    && crate::held::permits(st, holds.iter(), &a.account, &way, signin::Power::Use).is_ok()
            });
            if !holder {
                continue;
            }
            let Some(p) = self.packages.get(&way) else {
                continue;
            };
            if p.kps.is_empty() && p.last.is_none() {
                continue;
            }
            if !self.spend(&account, &[0; 32], TAKES_AN_HOUR, now) {
                return Err(Failure::Access("TooMany".into()));
            }
            let p = self.packages.get_mut(&way).ok_or_else(bad)?;
            let kp = if p.kps.is_empty() { p.last.clone() } else { Some(p.kps.remove(0)) };
            if let Some(kp) = kp {
                out.push(json!({ "way": hex::encode(way), "kp": kp }));
                w.put.insert(format!("k:{}", hex::encode(way)), serde_json::to_string(&p).map_err(|_| bad())?);
                // the taker means to add it again: its mark goes once a
                // commit of the taker's lands (`post`); the device asks
                // again at every sync until then
                if let Some(log) = self.logs.get_mut(&g) {
                    if let Some(takers) = log.behind.get_mut(&way) {
                        takers.insert(account);
                    }
                }
            }
        }
        let mut reply = Reply::json(json!(out));
        reply.writes = w;
        Ok(reply)
    }

    // one bundle appended to a set's group, by a way of an account holding
    // the set in the newest record, at the place its sender expects
    #[allow(clippy::too_many_arguments)]
    fn post(&mut self, owner: &Key, st: &State, holds: &[crate::held::Held], book: &Book, names_len: u64, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let r: Signed<Post> = serde_json::from_slice(body).map_err(|_| bad())?;
        let bundle = unb64(&r.body.bundle, BUNDLE_MAX)?;
        let record = hex32(&r.body.record).map_err(Failure::Malformed)?;
        let place = hex::decode(&r.body.place).map_err(|_| bad())?;
        let at = place_from(&place).ok_or_else(bad)?;
        let account = checked(owner, st, holds, "post", &r, &post_payload(&record, &place, r.body.after, &bundle), now)?;
        let ch = book.chains.get(&record).ok_or_else(|| Failure::Access("NotHolder".into()))?;
        if !keys_for(&ch.access, &account).iter().any(|k| same_where(&k.at, &at)) {
            return Err(Failure::Access("NotHolder".into()));
        }
        let g = group_id(&record, &at);
        if !bundle_ok(&bundle, &g) {
            return Err(Failure::Malformed(Malformed::Json));
        }
        // a commit claims no place past the record, and the position it is
        // posted at; its MLS epoch is at most one a commit for every entry
        // before it (the header is not authenticated: ordering and validity
        // are the devices' to check, and they refuse a commit out of place)
        let (epoch, place_at, names_at, after) = commit_header(&r.body.bundle).ok_or_else(bad)?;
        // no place past the record or the names log: a device would wait for it
        if place_at > ch.len || names_at > names_len {
            return Err(Failure::Access("Place".into()));
        }
        let log = self.logs.entry(g).or_default();
        let count = log.base + log.entries.len() as u64;
        if after != r.body.after || epoch > count {
            return Err(Failure::Access("Place".into()));
        }
        if r.body.after != count {
            let mut e = Reply::error(409, "refused: Behind");
            e.body = json!({ "error": "refused: Behind", "count": count }).to_string();
            return Ok(e);
        }
        let way = hex32(&r.by).map_err(Failure::Malformed)?;
        let mut e = Entry {
            a: hex::encode(way),
            b: r.body.bundle,
            o: hex::encode(account),
            s: false,
        };
        let size = entry_size(&e);
        e.s = size <= SMALL && !bundle_welcomes(&bundle);
        let l = self.limits.unwrap_or_default();
        let got = |m: &BTreeMap<String, usize>, k: &str| m.get(k).copied().unwrap_or(0);
        let full = if e.s {
            got(&self.way_small, &e.a) + size > l.small_way || got(&self.acct_small, &e.o) + size > l.small_account
        } else {
            got(&log.bytes, &e.a) + size > l.way_bytes
                || got(&self.acct_all, &e.o) + size > l.account_bytes
                || self.all + size > l.all.saturating_sub(l.reserve)
        };
        if full {
            return Err(Failure::Access("Full".into()));
        }
        // a small bundle within its budgets is never refused: past the
        // ceiling, room is made from the accounts using the most (checked
        // before anything is spent or evicted)
        if e.s && self.eviction_plan(size, l.all, l.need_keep).is_none() {
            return Err(Failure::Access("Full".into()));
        }
        if !self.spend_both(&way, &account, &g, l, now) {
            return Err(Failure::Access("TooMany".into()));
        }
        let mut w = Writes::default();
        if e.s {
            self.evict_for(size, l.all, l.need_keep, &mut w);
        }
        let log = self.logs.entry(g).or_default();
        let text = serde_json::to_string(&e).map_err(|_| bad())?;
        // JSON of base64 and hex is ASCII, so any byte offset is a char boundary
        for (i, p) in text.as_bytes().chunks(PART).enumerate() {
            w.put.insert(part_key(&g, count, i), String::from_utf8_lossy(p).into_owned());
        }
        if !e.s {
            *log.bytes.entry(e.a.clone()).or_default() += size;
        }
        log.entries.push_back(e.clone());
        // the ways this account took packages of to add again: added now
        let done: Vec<Key> = log.behind.iter().filter(|(_, t)| t.contains(&account)).map(|(w, _)| *w).collect();
        for d in done {
            log.behind.remove(&d);
            w.delete.push(behind_key(&g, &d));
        }
        // the oldest go once the group keeps more than its window
        let keep = self.keep.unwrap_or(GROUP_KEEP);
        let mut gone = Vec::new();
        while log.entries.len() > keep {
            let Some(old) = log.entries.pop_front() else { break };
            let n = serde_json::to_string(&old).map_or(1, |t| parts(t.len()));
            for i in 0..n {
                w.delete.push(part_key(&g, log.base, i));
            }
            if !old.s && !old.b.is_empty() {
                if let Some(b) = log.bytes.get_mut(&old.a) {
                    *b = b.saturating_sub(entry_size(&old));
                }
            }
            log.base += 1;
            gone.push(old);
        }
        self.count(&e, true);
        for old in &gone {
            self.count(old, false);
        }
        let mut reply = Reply::json(json!({ "seq": count }));
        reply.writes = w;
        Ok(reply)
    }

    // A way of a holder of the set says it is too far behind its group (its
    // Welcome or commits it needs are gone): the next holder who commits
    // removes its leaf and adds it again. Kept until a holder takes one of
    // its packages for that.
    fn behind(&mut self, owner: &Key, st: &State, holds: &[crate::held::Held], book: &Book, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let r: Signed<Behind> = serde_json::from_slice(body).map_err(|_| bad())?;
        let record = hex32(&r.body.record).map_err(Failure::Malformed)?;
        let place = hex::decode(&r.body.place).map_err(|_| bad())?;
        let at = place_from(&place).ok_or_else(bad)?;
        let account = checked(owner, st, holds, "behind", &r, &behind_payload(&record, &place), now)?;
        let ch = book.chains.get(&record).ok_or_else(|| Failure::Access("NotHolder".into()))?;
        if !keys_for(&ch.access, &account).iter().any(|k| same_where(&k.at, &at)) {
            return Err(Failure::Access("NotHolder".into()));
        }
        let way = hex32(&r.by).map_err(Failure::Malformed)?;
        let g = group_id(&record, &at);
        let mut reply = Reply::json(json!({ "ok": true }));
        let marks = &mut self.logs.entry(g).or_default().behind;
        if let std::collections::btree_map::Entry::Vacant(entry) = marks.entry(way) {
            entry.insert(Default::default());
            reply.writes.put.insert(behind_key(&g, &way), "1".into());
        }
        Ok(reply)
    }

    // a group's bundles from `from`, to whoever knows its id; `base` is the
    // first one kept, `behind` the ways to be added again
    fn read(&self, group: &str, query: Option<&str>) -> Reply {
        let Ok(g) = hex32(group) else {
            return Reply::error(400, "a group is 64 hex digits");
        };
        let mut from = 0u64;
        for pair in query.unwrap_or("").split('&') {
            if let Some(("from", v)) = pair.split_once('=') {
                from = v.parse().unwrap_or(0);
            }
        }
        let empty = Log::default();
        let log = self.logs.get(&g).unwrap_or(&empty);
        let count = log.base + log.entries.len() as u64;
        let skip = from.saturating_sub(log.base) as usize;
        let page: Vec<&String> = log.entries.iter().skip(skip).take(PAGE).map(|e| &e.b).collect();
        let behind: Vec<String> = log.behind.keys().map(hex::encode).collect();
        let v: Value = json!({ "count": count, "base": log.base, "from": from.max(log.base), "bundles": page, "behind": behind });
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

    fn entry(b: &str) -> String {
        serde_json::to_string(&Entry { a: "aa".into(), b: b.into(), o: String::new(), s: false }).unwrap()
    }

    #[test]
    fn a_log_restores_in_parts_from_its_base() {
        let mut s = Store::default();
        let g = [3u8; 32];
        let big = entry(&"A".repeat(PART * 2 + 10));
        // in any order; the oldest kept is 5
        assert!(s.restore_one(&part_key(&g, 6, 0), &entry("B")).unwrap());
        for (i, p) in big.as_bytes().chunks(PART).enumerate().rev() {
            assert!(s.restore_one(&part_key(&g, 5, i), std::str::from_utf8(p).unwrap()).unwrap());
        }
        assert!(!s.restore_one("a:x", "").unwrap());
        s.settle().unwrap();
        let log = &s.logs[&g];
        assert_eq!(log.base, 5);
        assert_eq!(log.entries.iter().map(|e| e.b.len()).collect::<Vec<_>>(), vec![PART * 2 + 10, 1]);
        // a gap is corruption
        assert!(s.restore_one(&part_key(&g, 8, 0), &entry("C")).unwrap());
        assert!(s.settle().is_err());
    }

    fn private(g: &Key) -> Vec<u8> {
        let mut b = vec![0, 1, 0, 2, 32];
        b.extend_from_slice(g);
        b.extend_from_slice(&[0; 16]);
        b
    }

    #[test]
    fn only_bundles_of_the_group_are_taken() {
        let g = [4u8; 32];
        let ok = json!({ "c": B64.encode(private(&g)), "k": B64.encode(private(&g)),
                         "w": B64.encode([0, 1, 0, 3, 0, 1, 0]) });
        assert!(bundle_ok(ok.to_string().as_bytes(), &g));
        assert!(!bundle_ok(ok.to_string().as_bytes(), &[5; 32]));
        let junk = json!({ "c": B64.encode([1, 2, 3]), "k": B64.encode(private(&g)) });
        assert!(!bundle_ok(junk.to_string().as_bytes(), &g));
        let bad_welcome = json!({ "c": B64.encode(private(&g)), "k": B64.encode(private(&g)), "w": "!" });
        assert!(!bundle_ok(bad_welcome.to_string().as_bytes(), &g));
        assert!(!bundle_ok(b"nonsense", &g));
    }

    // each thing a request says is in the bytes its signature is over
    #[test]
    fn every_part_of_a_request_is_under_its_signature() {
        let (a, b) = ([1; 32], [2; 32]);
        let k = |x: u8| vec![x; 3];
        let said = [
            request_bytes(&a, "take", &a, &a, 1, b"p"),
            request_bytes(&b, "take", &a, &a, 1, b"p"),
            request_bytes(&a, "post", &a, &a, 1, b"p"),
            request_bytes(&a, "take", &b, &a, 1, b"p"),
            request_bytes(&a, "take", &a, &b, 1, b"p"),
            request_bytes(&a, "take", &a, &a, 2, b"p"),
            request_bytes(&a, "take", &a, &a, 1, b"q"),
            publish_payload(&[k(1)], None),
            publish_payload(&[k(2)], None),
            publish_payload(&[k(1), k(2)], None),
            publish_payload(&[k(1)], Some(&k(2))),
            publish_payload(&[k(1)], Some(&k(3))),
            take_payload(&a, b"x", &[a]),
            take_payload(&b, b"x", &[a]),
            take_payload(&a, b"y", &[a]),
            take_payload(&a, b"x", &[b]),
            behind_payload(&a, b"z"),
            behind_payload(&b, b"z"),
            behind_payload(&a, b"w"),
            post_payload(&a, b"x", 1, b"bundle"),
            post_payload(&b, b"x", 1, b"bundle"),
            post_payload(&a, b"y", 1, b"bundle"),
            post_payload(&a, b"x", 2, b"bundle"),
            post_payload(&a, b"x", 1, b"other"),
        ];
        for (i, one) in said.iter().enumerate() {
            assert!(!said[..i].contains(one), "{i}");
        }
    }

    // only a member's listed way speaks, now
    #[test]
    fn a_request_is_taken_from_a_members_listed_way_only() {
        use commonty_accounts_core::username::Name;
        use ed25519_dalek::{Signer, SigningKey};
        let way = SigningKey::from_bytes(&[7; 32]);
        let me = way.verifying_key().to_bytes();
        let owner = [9; 32];
        let mut st = State::new(owner);
        st.names.accounts.push(log::Account { key: me, kind: log::Kind::Person, name: Name::new(b"mine").unwrap(),
            old: vec![], admin: false, renamed_at: 0, seen: 0 });
        st.signin.accounts.push(signin::Ways { account: me, root: me, storage: me,
            ways: vec![signin::Way { key: me, kind: signin::DEVICE }], removed: vec![], last: 0, vouched: vec![me], pending: vec![],
            vouched_adds: 1, other_adds: 0, rotations: 0, asked_at: 0, endorsed: vec![me], contested: vec![], asks: vec![], root_ask: None });
        let ask = |st: &State, at: u64, now: u64| {
            let sig = way.sign(&request_bytes(&owner, "take", &me, &me, at, b"p"));
            let r = Signed { account: hex::encode(me), by: hex::encode(me), at, signature: hex::encode(sig.to_bytes()), body: () };
            checked(&owner, st, &[], "take", &r, b"p", now).is_ok()
        };
        let now = 1000;
        assert!(ask(&st, now - AT_SLACK, now) && ask(&st, now + AT_SLACK, now));
        assert!(!ask(&st, now - AT_SLACK - 1, now) && !ask(&st, now + AT_SLACK + 1, now));
        let mut gone = st.clone();
        gone.names.removed.push(me);
        assert!(!ask(&gone, now, now), "a removed account");
        let mut unlisted = st.clone();
        unlisted.signin.accounts[0].ways.clear();
        assert!(!ask(&unlisted, now, now), "a way no longer listed");
    }

    #[test]
    fn lengths_and_message_shapes_are_read_exactly() {
        assert_eq!(unb64("YWJj", 3).ok(), Some(b"abc".to_vec()));
        assert!(unb64("YWJjZA==", 3).is_err() && unb64("YWJjZA==", 4).is_ok());
        // as long as the longest encoding with its slack, and one longer
        assert!(unb64(&"A".repeat(8), 3).is_err());
        assert_eq!(varint(&[5]), Some((5, 1)));
        assert_eq!(varint(&[0x41, 0x02]), Some((0x102, 2)));
        assert_eq!(varint(&[0x80, 1, 2, 3]), Some((0x10203, 4)));
        assert_eq!(varint(&[0xc0, 0, 0, 0]), None);
        let g = [5; 32];
        let mut m = vec![0, 1, 0, 2, 32];
        m.extend_from_slice(&g);
        m.extend_from_slice(&[0; 8]);
        assert!(!private_of(&m, &g), "nothing after the epoch");
        m.push(0);
        assert!(private_of(&m, &g) && !private_of(&m, &[6; 32]));
        for at in [1, 3] {
            let mut other = m.clone();
            other[at] += 1;
            assert!(!private_of(&other, &g), "another version, or another kind of message");
        }
        let welcome = |v: u16, w: u16, s: u16| [v.to_be_bytes(), w.to_be_bytes(), s.to_be_bytes()].concat();
        assert!(welcome_ok(&welcome(MLS10, WELCOME, SUITE)));
        for bad in [welcome(MLS10 + 1, WELCOME, SUITE), welcome(MLS10, PRIVATE, SUITE), welcome(MLS10, WELCOME, SUITE + 1)] {
            assert!(!welcome_ok(&bad), "{bad:?}");
        }
        let bundle = |w: &str| B64.encode(format!(r#"{{"c":"","k":""{w}}}"#));
        assert!(bundle_welcomes_b64(&bundle(r#","w":"x""#)));
        assert!(!bundle_welcomes_b64(&bundle("")) && !bundle_welcomes_b64("") && !bundle_welcomes_b64("!"));
        assert_ne!(behind_key(&g, &[1; 32]), behind_key(&g, &[2; 32]));
        assert_ne!(behind_key(&g, &[1; 32]), behind_key(&[6; 32], &[1; 32]));
    }

    // a log read back counts the bytes of its large bundles only, and room is
    // made from them: an evicted one keeps its place and counts no more
    #[test]
    fn bytes_are_counted_kept_and_given_back() {
        let g = [3u8; 32];
        let e = |a: &str, b: usize, s: bool| Entry { a: a.into(), b: "A".repeat(b), o: "o".into(), s };
        let log = [e("aa", PART * 2, false), e("aa", 10, true), e("bb", 0, false), e("aa", 100, false)];
        let mut s = Store::default();
        for (i, entry) in log.iter().enumerate() {
            let text = serde_json::to_string(entry).unwrap();
            for (p, part) in text.as_bytes().chunks(PART).enumerate() {
                assert!(s.restore_one(&part_key(&g, i as u64, p), std::str::from_utf8(part).unwrap()).unwrap());
            }
        }
        s.settle().unwrap();
        let bytes = s.logs[&g].bytes.clone();
        assert_eq!(bytes, [("aa".to_string(), PART * 2 + 2 + 100 + 2)].into_iter().collect());
        let all: usize = log.iter().filter(|e| !e.b.is_empty()).map(entry_size).sum();
        assert_eq!(s.all, all);
        // exactly the room there is: nothing goes
        assert_eq!(s.eviction_plan(5, all + 5, 1), Some(vec![]));
        assert_eq!(s.eviction_plan(6, all + 5, 1), Some(vec![(g, 0)]));
        let mut w = Writes::default();
        assert!(s.evict_for(6, all + 5, 1, &mut w));
        assert_eq!(s.logs[&g].bytes["aa"], 102);
        assert_eq!(s.all, all - PART * 2 - 2);
        assert_eq!(w.delete, [part_key(&g, 0, 1), part_key(&g, 0, 2)]);
        assert_eq!(w.put.keys().cloned().collect::<Vec<_>>(), [part_key(&g, 0, 0)]);
    }
}
