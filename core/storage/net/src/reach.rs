//! Reach records and the reach book (docs/design/addresses.md): where each
//! box answers directly and the relay it offers, as the box itself signed
//! them. No Worker keeps them: a box hands its own record and the newest it
//! has of every other box to the fleet's boxes and to members' devices, and
//! the storage Worker only vouches, keeping nothing, that a relay names the
//! address its box spoke from.
//!
//! A record is its box's own word, so a box passing on another's can only
//! withhold it or pass an older one: the newest that checks out wins.
use crate::arbiter::{addr_ok, addrs_message, addrs_shape, relay_message, relay_ok, FleetBox, RelayRecord, RELAY_FRESH};
use crate::wire::{hex, now, Key};
use commonty_storage::homes::{self, Statement};
use commonty_storage::locate::Named;
use commonty_transport::RelaySpec;
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const FILE: &str = "reach-book";

// a relay's voucher counts this long: a relay named while Cloudflare is down
// keeps working through a long outage, one that moved needs a new one
pub const VOUCH_FOR: u64 = 30 * 24 * 60 * 60;
// a box signs its addresses again daily: older than this, they are not used
pub const ADDRS_FRESH: u64 = 3 * 24 * 60 * 60;
// how far ahead of this node's clock a signed time may be: a record from
// later than that is refused, so it cannot stay "newest" for ever
pub const AHEAD: u64 = 5 * 60;
// the most records a book holds: one a box of the list, and never more
pub const MOST_RECORDS: usize = 4096;

// signed at `at`, seen at `t`: not from the future, nor older than `most`
pub(crate) fn timely(at: u64, t: u64, most: u64) -> bool {
    at <= t.saturating_add(AHEAD) && t.saturating_sub(at) < most
}

// what the storage Worker signs at a bind whose relay names the address the
// bind came from (workers/storage relayVouchMessage); it keeps nothing
pub fn vouch_message(key: &Key, spec: &str, at: u64) -> String {
    format!("commonty storage relay vouch v1\n{}\n{spec}\n{at}", hex(key))
}

// One box's record, as it signed it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub key: Key,
    // where it answers directly, whole as it signed it, to hand on; none in
    // what a guest is told. To be used, only what `reachable` gives
    pub addrs: Vec<String>,
    pub addrs_at: u64,
    pub addrs_sig: Option<[u8; 64]>,
    // the relay it offers: spec, found reachable from outside, when, its
    // signature, and the Worker's voucher (when, signature)
    pub relay: Option<Relay>,
    // the room it has for copies now, as it signed it (copies.rs)
    pub room: Option<crate::copies::Room>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relay {
    pub spec: String,
    pub ok: bool,
    pub at: u64,
    pub sig: [u8; 64],
    pub vouch_at: u64,
    pub vouch_sig: [u8; 64],
}

pub(crate) fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

fn sig64(v: &Value) -> Option<[u8; 64]> {
    unhex(v.as_str()?)?.try_into().ok()
}

pub(crate) fn verify(key: &Key, message: &str, sig: &[u8; 64]) -> bool {
    VerifyingKey::from_bytes(key)
        .and_then(|k| k.verify_strict(message.as_bytes(), &Signature::from_bytes(sig)))
        .is_ok()
}

impl Record {
    pub fn to_json(&self) -> Value {
        let mut v = json!({ "key": hex(&self.key) });
        if let Some(sig) = &self.addrs_sig {
            v["addrs"] = json!(self.addrs);
            v["addrs_at"] = json!(self.addrs_at);
            v["addrs_sig"] = json!(hex(sig));
        }
        if let Some(r) = &self.relay {
            v["relay"] = json!(r.spec);
            v["relay_ok"] = json!(r.ok);
            v["relay_at"] = json!(r.at);
            v["relay_sig"] = json!(hex(&r.sig));
            // a withdrawal (no relay) needs no voucher
            if !r.spec.is_empty() {
                v["vouch_at"] = json!(r.vouch_at);
                v["vouch_sig"] = json!(hex(&r.vouch_sig));
            }
        }
        if let Some(room) = &self.room {
            v["room"] = room.to_json();
        }
        v
    }

    // what of it still counts at `t`: addresses signed within ADDRS_FRESH,
    // a relay within RELAY_FRESH and vouched within VOUCH_FOR; None when
    // nothing does. Checked on every use, not only when read.
    pub fn current(&self, t: u64) -> Option<Record> {
        let mut r = self.clone();
        if r.addrs_sig.is_some() && !timely(r.addrs_at, t, ADDRS_FRESH) {
            r.addrs.clear();
            r.addrs_at = 0;
            r.addrs_sig = None;
        }
        if r.relay.as_ref().is_some_and(|x| !timely(x.at, t, RELAY_FRESH) || (!x.spec.is_empty() && !timely(x.vouch_at, t, VOUCH_FOR))) {
            r.relay = None;
        }
        if r.room.as_ref().is_some_and(|x| !timely(x.at, t, crate::copies::ROOM_FRESH)) {
            r.room = None;
        }
        (r.addrs_sig.is_some() || r.relay.is_some() || r.room.is_some()).then_some(r)
    }

    // read and checked: the box's signatures over what it says, and the
    // Worker's voucher over its relay. A part that does not check out is
    // dropped; a record with neither part left is none.
    pub fn from_json(v: &Value, worker: &Key, t: u64) -> Option<Record> {
        let key: Key = unhex(v["key"].as_str()?)?.try_into().ok()?;
        let direct = (|| {
            let addrs: Vec<String> = v["addrs"].as_array()?.iter().map(|a| a.as_str().map(str::to_string)).collect::<Option<_>>()?;
            if !addrs_shape(&addrs) || !(addrs.is_empty() || addrs.iter().any(|a| addr_ok(a))) {
                return None;
            }
            let at = v["addrs_at"].as_u64()?;
            let sig = sig64(&v["addrs_sig"])?;
            (timely(at, t, ADDRS_FRESH) && verify(&key, &addrs_message(&key, at, &addrs), &sig)).then_some((addrs, at, sig))
        })();
        let relay = (|| {
            let spec = v["relay"].as_str()?.to_string();
            let ok = v["relay_ok"].as_bool()?;
            let at = v["relay_at"].as_u64()?;
            let sig = sig64(&v["relay_sig"])?;
            // the box offers no relay now: signed, it clears an older one held
            if spec.is_empty() {
                return (!ok && timely(at, t, RELAY_FRESH) && verify(&key, &relay_message(&key, at, "", false), &sig))
                    .then_some(Relay { spec, ok, at, sig, vouch_at: 0, vouch_sig: [0; 64] });
            }
            let parsed = RelaySpec::parse(&spec)?;
            let vouch_at = v["vouch_at"].as_u64()?;
            let vouch_sig = sig64(&v["vouch_sig"])?;
            let fresh = timely(at, t, RELAY_FRESH) && timely(vouch_at, t, VOUCH_FOR);
            (relay_ok(&parsed)
                && parsed.to_string() == spec
                && fresh
                && verify(&key, &relay_message(&key, at, &spec, ok), &sig)
                && verify(worker, &vouch_message(&key, &spec, vouch_at), &vouch_sig))
            .then_some(Relay { spec, ok, at, sig, vouch_at, vouch_sig })
        })();
        let room = crate::copies::Room::from_json(&v["room"]).filter(|r| r.valid(&key, t));
        if direct.is_none() && relay.is_none() && room.is_none() {
            return None;
        }
        let (addrs, addrs_at, addrs_sig) = match direct {
            Some((a, at, sig)) => (a, at, Some(sig)),
            None => (Vec::new(), 0, None),
        };
        Some(Record { key, addrs, addrs_at, addrs_sig, relay, room })
    }

    // its addresses this node takes, which alone it may dial
    pub fn reachable(&self) -> Vec<String> {
        self.addrs.iter().filter(|a| addr_ok(a)).cloned().collect()
    }

    // the relay as the boxes list used to carry it
    pub fn relay_record(&self) -> Option<RelayRecord> {
        let r = self.relay.as_ref().filter(|r| !r.spec.is_empty())?;
        Some(RelayRecord { spec: RelaySpec::parse(&r.spec)?, ok: r.ok, at: r.at })
    }
}

// Every box's newest record this node has: from the box itself, from other
// boxes, from its own disk
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Book {
    pub records: BTreeMap<Key, Record>,
    // what boxes saw of each other, for homes (commonty_storage::homes),
    // each signed by its observer
    pub homes: Vec<Statement>,
    // the owners' own names for boxes' homes, each signed by an owner's
    // device; checked against the owner's account where it is used
    pub named: Vec<Named>,
    // boxes that will not run a copy the placement names them for, each
    // signed by its box (copies.rs): they are placed around
    pub declines: Vec<crate::copies::Decline>,
    // what boxes saw of members' sites that was not deployed (doubts.rs)
    pub doubts: Vec<crate::doubts::Doubt>,
}

// the most observer statements, and owners' names, a book holds
pub const MOST_STATEMENTS: usize = 16384;

pub fn named_json(n: &Named) -> Value {
    json!({ "box": hex(&n.box_key), "home": n.home, "at": n.at, "signer": hex(&n.signer), "sig": hex(&n.sig) })
}

pub fn named_from(v: &Value) -> Option<Named> {
    let key = |x: &Value| -> Option<Key> { unhex(x.as_str()?)?.try_into().ok() };
    let home = v["home"].as_str()?.to_string();
    (home.len() <= 64 && home.bytes().all(|b| (0x20..0x7f).contains(&b))).then_some(())?;
    Some(Named { box_key: key(&v["box"])?, home, at: v["at"].as_u64()?, signer: key(&v["signer"])?, sig: sig64(&v["sig"])? })
}

// a name as its signer signed it (home_message), not dated ahead of `t`
// (names are dated in milliseconds), its home one opaque label
pub fn named_ok(n: &Named, t: u64) -> bool {
    // an empty home hands the box back to the home the boxes saw
    n.home.len() <= 64
        && n.home.bytes().all(|b| b.is_ascii_hexdigit())
        && n.at <= t.saturating_add(AHEAD).saturating_mul(1000)
        && verify(&n.signer, &commonty_storage::locate::home_message(&n.box_key, &n.home, n.at), &n.sig)
}

// the newest checked name of each box by each signer, at most MOST_STATEMENTS
fn newest_named(all: impl IntoIterator<Item = Named>) -> Vec<Named> {
    let t = now();
    let mut by: BTreeMap<(Key, Key), Named> = BTreeMap::new();
    for n in all.into_iter().filter(|n| named_ok(n, t)) {
        if by.get(&(n.box_key, n.signer)).is_none_or(|o| n.at > o.at) {
            by.insert((n.box_key, n.signer), n);
        }
    }
    let mut out: Vec<Named> = by.into_values().collect();
    out.sort_by_key(|x| std::cmp::Reverse(x.at));
    out.truncate(MOST_STATEMENTS);
    out.sort_by_key(|n| (n.box_key, n.signer));
    out
}

impl Book {
    // A record's parts taken each when newer than the part held for its box:
    // addresses by when they were signed, the relay by when it was, so a
    // record with only a newer relay (as a guest's) never drops addresses
    // held, nor the other way round. Whether anything was newer.
    pub fn take(&mut self, r: Record) -> bool {
        if !self.records.contains_key(&r.key) && self.records.len() >= MOST_RECORDS {
            return false;
        }
        let held = self.records.entry(r.key).or_insert_with(|| Record {
            key: r.key, addrs: Vec::new(), addrs_at: 0, addrs_sig: None, relay: None, room: None,
        });
        let mut newer = false;
        if r.addrs_sig.is_some() && (held.addrs_sig.is_none() || r.addrs_at > held.addrs_at) {
            held.addrs = r.addrs;
            held.addrs_at = r.addrs_at;
            held.addrs_sig = r.addrs_sig;
            newer = true;
        }
        if let Some(relay) = r.relay {
            if held.relay.as_ref().is_none_or(|h| relay.at > h.at) {
                held.relay = Some(relay);
                newer = true;
            }
        }
        if let Some(room) = r.room {
            if held.room.as_ref().is_none_or(|h| room.at > h.at) {
                held.room = Some(room);
                newer = true;
            }
        }
        newer
    }

    // a box's own record, as it signed it now: whatever was held for it goes
    pub fn put(&mut self, r: Record) {
        if self.records.contains_key(&r.key) || self.records.len() < MOST_RECORDS {
            self.records.insert(r.key, r);
        }
    }

    // the files of a site that boxes saw answered wrongly
    pub fn doubted(&self, label: &str) -> Vec<String> {
        let t = now();
        let of = self.doubts.iter().filter(|d| d.seen.label == label && d.current(t)).map(|d| d.seen.file.clone());
        of.collect::<std::collections::BTreeSet<_>>().into_iter().collect()
    }

    // the ids of the fleet services the boxes' rooms say they can run
    pub fn fleet_ids(&self) -> std::collections::BTreeSet<[u8; 32]> {
        self.records.values().filter_map(|r| r.room.as_ref()).flat_map(|r| r.fleet.iter()).map(|n| crate::copies::fleet_service(n)).collect()
    }

    // only what still counts at `t` (Record::current)
    pub fn current(&self, t: u64) -> Book {
        Book {
            records: self.records.values().filter_map(|r| r.current(t)).map(|r| (r.key, r)).collect(),
            homes: self.homes.iter().filter(|s| s.valid(t)).cloned().collect(),
            named: self.named.clone(),
            declines: self.declines.iter().filter(|d| d.current(t)).cloned().collect(),
            doubts: self.doubts.iter().filter(|d| d.current(t)).cloned().collect(),
        }
    }

    // every record, statement and name of `other` that is newer here; how
    // many were
    pub fn merge(&mut self, other: Book) -> usize {
        let records = other.records.into_values().filter(|r| self.take(r.clone())).count();
        let before: std::collections::BTreeSet<Statement> = self.homes.iter().cloned().collect();
        self.homes = homes::newest(self.homes.drain(..).chain(other.homes), now(), MOST_STATEMENTS);
        let statements = self.homes.iter().filter(|s| !before.contains(*s)).count();
        let named_before: std::collections::BTreeSet<(Key, Key, u64)> = self.named.iter().map(|n| (n.box_key, n.signer, n.at)).collect();
        self.named = newest_named(self.named.drain(..).chain(other.named));
        let names = self.named.iter().filter(|n| !named_before.contains(&(n.box_key, n.signer, n.at))).count();
        let declines_before: std::collections::BTreeSet<crate::copies::Decline> = self.declines.iter().cloned().collect();
        let fleet = self.fleet_ids();
        self.declines = crate::copies::newest_declines(self.declines.drain(..).chain(other.declines), now(), &fleet);
        let declines = self.declines.iter().filter(|d| !declines_before.contains(*d)).count();
        let doubts_before: std::collections::BTreeSet<crate::doubts::Doubt> = self.doubts.iter().cloned().collect();
        self.doubts = crate::doubts::newest(self.doubts.drain(..).chain(other.doubts), now());
        let doubts = self.doubts.iter().filter(|d| !doubts_before.contains(*d)).count();
        records + statements + names + declines + doubts
    }

    // a statement this box made of what it saw, or a name an owner's device
    // gave it, into the book
    pub fn take_statements(&mut self, statements: Vec<Statement>, named: Vec<Named>) -> usize {
        self.merge(Book { records: BTreeMap::new(), homes: statements, named, ..Book::default() })
    }

    // only the boxes the signed boxes list names: a box gone from it is
    // nobody's to reach, and no statement of it counts
    pub fn keep_only(&mut self, keys: &[Key]) {
        self.records.retain(|k, _| keys.contains(k));
        let set: std::collections::BTreeSet<Key> = keys.iter().copied().collect();
        self.homes.retain(|s| s.names_only(&set));
        self.named.retain(|n| set.contains(&n.box_key));
        self.declines.retain(|d| set.contains(&d.box_key));
        self.doubts.retain(|d| set.contains(&d.box_key));
    }

    // each listed box's home (commonty_storage::homes::compute), a group
    // a home of its own only when one of `trusted` outside it saw it
    pub fn homes_of(&self, keys: &[Key], trusted: &[Key], t: u64) -> BTreeMap<Key, String> {
        homes::compute(&self.homes, &keys.iter().copied().collect(), &trusted.iter().copied().collect(), t)
    }

    // what a guest is told: the relays alone, never a house address
    pub fn for_guest(&self) -> Book {
        let mut out = self.current(now());
        // nor what boxes saw of each other, nor the owners' names
        out.homes.clear();
        out.named.clear();
        out.declines.clear();
        out.doubts.clear();
        out.records.retain(|_, r| r.relay.as_ref().is_some_and(|x| !x.spec.is_empty()));
        for r in out.records.values_mut() {
            r.addrs.clear();
            r.addrs_at = 0;
            r.addrs_sig = None;
            r.room = None;
        }
        out
    }

    // what still counts, as it is written and handed out
    pub fn to_json(&self) -> Value {
        let now = self.current(now());
        json!({
            "records": now.records.values().map(Record::to_json).collect::<Vec<_>>(),
            "homes": now.homes.iter().map(Statement::to_json).collect::<Vec<_>>(),
            "named": now.named.iter().map(named_json).collect::<Vec<_>>(),
            "declines": now.declines.iter().map(crate::copies::Decline::to_json).collect::<Vec<_>>(),
            "doubts": now.doubts.iter().map(crate::doubts::Doubt::to_json).collect::<Vec<_>>(),
        })
    }

    // what checks out of a book read from anywhere: a box, the disk
    pub fn from_json(v: &Value, worker: &Key, t: u64) -> Book {
        let mut out = Book::default();
        for r in v["records"].as_array().into_iter().flatten().take(MOST_RECORDS) {
            if let Some(r) = Record::from_json(r, worker, t) {
                out.take(r);
            }
        }
        let statements = v["homes"].as_array().into_iter().flatten().take(MOST_STATEMENTS).filter_map(Statement::from_json);
        out.homes = homes::newest(statements, t, MOST_STATEMENTS);
        out.named = newest_named(v["named"].as_array().into_iter().flatten().take(MOST_STATEMENTS).filter_map(named_from));
        let fleet = out.fleet_ids();
        out.declines = crate::copies::newest_declines(
            v["declines"].as_array().into_iter().flatten().take(MOST_STATEMENTS).filter_map(crate::copies::Decline::from_json),
            t,
            &fleet,
        );
        out.doubts = crate::doubts::newest(v["doubts"].as_array().into_iter().flatten().take(MOST_STATEMENTS).filter_map(crate::doubts::Doubt::from_json), t);
        out
    }

    pub fn parse(text: &[u8], worker: &Key) -> Book {
        serde_json::from_slice(text).map(|v| Book::from_json(&v, worker, now())).unwrap_or_default()
    }

    // The boxes list with where each answers filled in from the book, part
    // by part: the book's addresses where it holds current ones, its relay
    // (or the box's word that it offers none) where it holds that. What the
    // list carried otherwise stays: a Worker from before the reach book
    // lists the boxes' own signed addresses (arbiter::legacy_reach), and a
    // box's settings may, in tests.
    pub fn apply(&self, boxes: &mut [FleetBox]) {
        let t = now();
        for b in boxes {
            if let Some(r) = self.records.get(&b.key).and_then(|r| r.current(t)) {
                if r.addrs_sig.is_some() {
                    b.addrs = r.reachable();
                }
                if r.relay.is_some() {
                    b.relay = r.relay_record();
                }
            }
        }
    }

    // The addresses an old Worker's list carries (`text`, as heard), as the
    // boxes signed them: records for the book, so this box hands them on to
    // devices and boxes that ask it (docs/design/addresses.md, Migration).
    // Relays there carry no voucher, so none is taken into the book.
    pub fn from_legacy_list(text: &str, t: u64) -> Book {
        let mut out = Book::default();
        let Ok(v) = serde_json::from_str::<Value>(text) else { return out };
        for e in v["boxes"].as_array().into_iter().flatten().take(MOST_RECORDS) {
            if e.get("addrs").is_none() {
                continue;
            }
            // the addresses part alone
            let only = json!({ "key": e["key"], "addrs": e["addrs"], "addrs_at": e["addrs_at"], "addrs_sig": e["addrs_sig"] });
            if let Some(r) = Record::from_json(&only, &[0; 32], t) {
                out.take(r);
            }
        }
        out
    }
}

// What a box answers to Op::Reach: the book, sealed to the asker's one-time
// key (its whole body); None for a body that is no key
pub fn sealed_answer(book: &Book, body: &[u8]) -> Option<Vec<u8>> {
    let to: [u8; 32] = body.try_into().ok()?;
    let plain = serde_json::to_vec(&book.to_json()).ok()?;
    crypto_box::PublicKey::from_bytes(to).seal(&mut crypto_box::aead::OsRng, &plain).ok()
}

// A one-time key to ask with, and the body that carries its public half
pub fn asking() -> (crypto_box::SecretKey, Vec<u8>) {
    let secret = crypto_box::SecretKey::generate(&mut crypto_box::aead::OsRng);
    let body = secret.public_key().to_bytes().to_vec();
    (secret, body)
}

// The book a box sealed to `secret`, what of it checks out
pub fn open_answer(secret: &crypto_box::SecretKey, sealed: &[u8], worker: &Key) -> Option<Book> {
    let plain = secret.unseal(sealed).ok()?;
    Some(Book::parse(&plain, worker))
}

// The book from the box `store` reaches, asked by a box of the list or a
// member's device (server.rs answers no one else)
pub fn ask(store: &crate::remote::RemoteStore, worker: &Key) -> std::io::Result<Book> {
    let (secret, body) = asking();
    let a = store.call(crate::wire::Op::Reach, "", 0, 0, body)?;
    if a.status != crate::wire::Status::Ok {
        return Err(std::io::Error::other(format!("reach: {:?}", a.status)));
    }
    open_answer(&secret, &a.body, worker).ok_or_else(|| std::io::Error::other("reach: the answer does not open"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    const SPEC: &str = "https://81.2.69.142:443 7842 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn record(boxk: &SigningKey, worker: &SigningKey, at: u64, addrs: &[&str], spec: Option<&str>) -> Value {
        let key = boxk.verifying_key().to_bytes();
        let addrs: Vec<String> = addrs.iter().map(|a| a.to_string()).collect();
        let mut v = json!({ "key": hex(&key), "addrs": addrs, "addrs_at": at,
            "addrs_sig": hex(&boxk.sign(addrs_message(&key, at, &addrs).as_bytes()).to_bytes()) });
        if let Some(spec) = spec {
            v["relay"] = json!(spec);
            v["relay_ok"] = json!(true);
            v["relay_at"] = json!(at);
            v["relay_sig"] = json!(hex(&boxk.sign(relay_message(&key, at, spec, true).as_bytes()).to_bytes()));
            v["vouch_at"] = json!(at);
            v["vouch_sig"] = json!(hex(&worker.sign(vouch_message(&key, spec, at).as_bytes()).to_bytes()));
        }
        v
    }

    #[test]
    fn a_record_counts_only_as_its_box_signed_it_and_its_relay_only_vouched() {
        let worker = SigningKey::from_bytes(&[1; 32]);
        let wk = worker.verifying_key().to_bytes();
        let boxk = SigningKey::from_bytes(&[2; 32]);
        let t = now();
        let good = record(&boxk, &worker, t, &["http://192.168.1.21:7480"], Some(SPEC));
        let r = Record::from_json(&good, &wk, t).unwrap();
        assert_eq!(r.addrs, vec!["http://192.168.1.21:7480"]);
        assert!(r.relay_record().is_some_and(|x| x.ok));
        assert_eq!(Record::from_json(&r.to_json(), &wk, t), Some(r.clone()));

        // another box's signature over the addresses: nothing
        let mut forged = good.clone();
        forged["addrs"] = json!(["http://192.168.1.99:7480"]);
        // the addresses no longer check out: dropped, the relay part kept
        let r = Record::from_json(&forged, &wk, t).unwrap();
        assert!(r.addrs.is_empty() && r.addrs_sig.is_none() && r.relay.is_some());
        // a relay the Worker did not vouch for, or vouched for long ago:
        // the addresses stay, the relay goes
        let stranger = SigningKey::from_bytes(&[3; 32]);
        let unvouched = record(&boxk, &stranger, t, &["http://192.168.1.21:7480"], Some(SPEC));
        let r = Record::from_json(&unvouched, &wk, t).unwrap();
        assert!(r.relay.is_none() && r.addrs.len() == 1);
        let old = record(&boxk, &worker, t - VOUCH_FOR, &["http://192.168.1.21:7480"], Some(SPEC));
        assert!(Record::from_json(&old, &wk, t).is_none(), "addresses and relay both too old");
        // signed in the future: refused, so it cannot stay newest
        let ahead = record(&boxk, &worker, t + AHEAD + 60, &["http://192.168.1.21:7480"], Some(SPEC));
        assert!(Record::from_json(&ahead, &wk, t).is_none());
        let soon = record(&boxk, &worker, t + 60, &["http://192.168.1.21:7480"], Some(SPEC));
        assert!(Record::from_json(&soon, &wk, t).is_some_and(|r| r.relay.is_some()), "a clock a little ahead is fine");
        let stale = record(&boxk, &worker, t - ADDRS_FRESH, &["http://192.168.1.21:7480"], None);
        assert!(Record::from_json(&stale, &wk, t).is_none());
        // a box may not point at local services
        let local = record(&boxk, &worker, t, &["http://127.0.0.1:7480"], None);
        assert!(Record::from_json(&local, &wk, t).is_none());
        // what a guest reads: the relay alone, still the box's and vouched
        let mut book = Book::default();
        book.take(Record::from_json(&good, &wk, t).unwrap());
        let guest = book.for_guest().to_json();
        let r = Record::from_json(&guest["records"][0], &wk, t).unwrap();
        assert!(r.addrs.is_empty() && r.relay.is_some());
    }

    // An address this node does not take (a test network's, 2026-12-23) says
    // nothing of the others the box signed: those are used, that one never,
    // and the list is handed on whole, as signed
    #[test]
    fn threat_one_odd_address_neither_cuts_a_box_off_nor_is_dialed() {
        let worker = SigningKey::from_bytes(&[1; 32]);
        let wk = worker.verifying_key().to_bytes();
        let boxk = SigningKey::from_bytes(&[2; 32]);
        let key = boxk.verifying_key().to_bytes();
        let t = now();
        let odd = ["http://10.1.0.11:7480", "http://[2001:db8:1::1]:7480", "http://127.0.0.1:7480", "udp://10.1.0.11:7481"];
        let mut book = Book::default();
        book.take(Record::from_json(&record(&boxk, &worker, t, &odd, None), &wk, t).unwrap());
        // passed on twice, it still checks out
        for _ in 0..2 {
            book = Book::parse(&serde_json::to_vec(&book.to_json()).unwrap(), &wk);
        }
        assert_eq!(book.records[&key].addrs, odd);
        let good = vec!["http://10.1.0.11:7480", "udp://10.1.0.11:7481"];
        assert_eq!(book.records[&key].reachable(), good);
        let mut boxes = vec![FleetBox { name: "b".into(), key, at: 1, tpm_sig: None, addrs: vec![], relay: None }];
        book.apply(&mut boxes);
        assert_eq!(boxes[0].addrs, good, "what repair dials");
        // from an old Worker's list the same
        let (legacy, _) = crate::arbiter::legacy_reach(&record(&boxk, &worker, t, &odd, None), &key);
        assert_eq!(legacy, good);
        // a list one signature would fit two readings of, one too long, or
        // five: refused whole
        for bad in [&["http://10.1.0.11:7480,http://10.1.0.12:7480"][..], &["http://10.1.0.11:7480", &"x".repeat(65)], &["http://10.1.0.11:7480"; 5]] {
            assert!(Record::from_json(&record(&boxk, &worker, t, bad, None), &wk, t).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn the_newest_record_wins_and_a_guest_gets_relays_only() {
        let worker = SigningKey::from_bytes(&[1; 32]);
        let wk = worker.verifying_key().to_bytes();
        let a = SigningKey::from_bytes(&[2; 32]);
        let b = SigningKey::from_bytes(&[4; 32]);
        let t = now();
        let mut book = Book::default();
        assert!(book.take(Record::from_json(&record(&a, &worker, t - 10, &["http://192.168.1.21:7480"], None), &wk, t).unwrap()));
        assert!(book.take(Record::from_json(&record(&a, &worker, t, &["http://192.168.1.22:7480"], Some(SPEC)), &wk, t).unwrap()));
        // an older one passed on by another box changes nothing
        assert!(!book.take(Record::from_json(&record(&a, &worker, t - 5, &["http://192.168.1.23:7480"], None), &wk, t).unwrap()));
        assert_eq!(book.records[&a.verifying_key().to_bytes()].addrs, vec!["http://192.168.1.22:7480"]);
        book.take(Record::from_json(&record(&b, &worker, t, &["http://192.168.1.30:7480"], None), &wk, t).unwrap());

        let text = serde_json::to_vec(&book.to_json()).unwrap();
        assert_eq!(Book::parse(&text, &wk), book);
        // a book holds at most MOST_RECORDS
        let mut full = Book::default();
        for i in 0..MOST_RECORDS {
            let mut k = [0u8; 32];
            k[..8].copy_from_slice(&(i as u64).to_le_bytes());
            full.records.insert(k, Record { key: k, addrs: vec![], addrs_at: 0, addrs_sig: None, relay: None, room: None });
        }
        assert!(!full.take(Record::from_json(&record(&b, &worker, t, &["http://192.168.1.30:7480"], None), &wk, t).unwrap()));
        assert_eq!(Book::parse(&text, &[9; 32]).records.len(), 2, "addresses need no voucher");
        assert!(Book::parse(&text, &[9; 32]).records.values().all(|r| r.relay.is_none()));

        // a relay-only record, newer, as a guest is told: the relay moves on,
        // the addresses held stay
        let ka = a.verifying_key().to_bytes();
        let later = Record::from_json(&record(&a, &worker, t + 1, &["http://192.168.1.29:7480"], Some(SPEC)), &wk, t + 1).unwrap();
        let mut relay_only = Book::default();
        relay_only.take(later);
        assert!(book.merge(relay_only.for_guest()) == 1);
        assert_eq!(book.records[&ka].addrs, vec!["http://192.168.1.22:7480"]);
        assert_eq!(book.records[&ka].relay.as_ref().unwrap().at, t + 1);
        // and older addresses never replace newer ones
        assert!(!book.take(Record::from_json(&record(&a, &worker, t - 2, &["http://192.168.1.24:7480"], None), &wk, t).unwrap()));
        let guest = book.for_guest();
        assert!(guest.records.values().all(|r| r.addrs.is_empty()));
        assert!(guest.records[&a.verifying_key().to_bytes()].relay.is_some());
        assert_eq!(guest.records.len(), 1, "a box with no relay is not told to a guest");

        // sealed to the asker: only its one-time key opens it
        let (secret, body) = asking();
        let sealed = sealed_answer(&book, &body).unwrap();
        assert!(!String::from_utf8_lossy(&sealed).contains("192.168"));
        assert_eq!(open_answer(&secret, &sealed, &wk), Some(book.clone()));
        assert_eq!(open_answer(&asking().0, &sealed, &wk), None);
        assert!(sealed_answer(&book, b"short").is_none());

        book.keep_only(&[b.verifying_key().to_bytes()]);
        assert_eq!(book.records.len(), 1);
    }
}

#[cfg(test)]
mod expiry_tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    const SPEC: &str = "https://81.2.69.142:443 7842 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn rec(boxk: &SigningKey, worker: &SigningKey, addrs_at: u64, relay_at: u64, vouch_at: u64, spec: &str) -> Record {
        let key = boxk.verifying_key().to_bytes();
        let addrs = vec!["http://192.168.1.21:7480".to_string()];
        Record {
            key,
            addrs_sig: Some(boxk.sign(addrs_message(&key, addrs_at, &addrs).as_bytes()).to_bytes()),
            addrs,
            addrs_at,
            relay: Some(Relay {
                spec: spec.into(),
                ok: !spec.is_empty(),
                at: relay_at,
                sig: boxk.sign(relay_message(&key, relay_at, spec, !spec.is_empty()).as_bytes()).to_bytes(),
                vouch_at,
                vouch_sig: worker.sign(vouch_message(&key, spec, vouch_at).as_bytes()).to_bytes(),
            }),
            room: None,
        }
    }

    fn listed(key: Key) -> FleetBox {
        FleetBox { name: "a".into(), key, at: 1, tpm_sig: None, addrs: vec![], relay: None }
    }

    // a record held past its time is not used nor handed out, whatever was
    // held: addresses after ADDRS_FRESH, a relay after RELAY_FRESH or once
    // its voucher is older than VOUCH_FOR
    #[test]
    fn what_ran_out_is_neither_used_nor_handed_out() {
        let (boxk, worker) = (SigningKey::from_bytes(&[2; 32]), SigningKey::from_bytes(&[1; 32]));
        let key = boxk.verifying_key().to_bytes();
        let t = now();
        let mut book = Book::default();
        book.put(rec(&boxk, &worker, t - ADDRS_FRESH - 1, t - 10, t - 10, SPEC));
        let mut boxes = vec![listed(key)];
        book.apply(&mut boxes);
        assert!(boxes[0].addrs.is_empty() && boxes[0].relay.is_some(), "old addresses used");
        assert!(book.to_json()["records"][0].get("addrs").is_none(), "old addresses handed out");

        let mut book = Book::default();
        book.put(rec(&boxk, &worker, t - 10, t - RELAY_FRESH - 1, t - 10, SPEC));
        let mut boxes = vec![listed(key)];
        book.apply(&mut boxes);
        assert!(boxes[0].relay.is_none() && !boxes[0].addrs.is_empty(), "an old relay used");
        assert!(book.for_guest().records.is_empty(), "an old relay told a guest");

        let mut book = Book::default();
        book.put(rec(&boxk, &worker, t - VOUCH_FOR - 1, t - 10, t - VOUCH_FOR - 1, SPEC));
        assert!(book.current(t).records.is_empty(), "a relay vouched for long ago, beside old addresses");
        assert_eq!(book.to_json()["records"].as_array().unwrap().len(), 0);
    }

    // a box that offers no relay any more says so, signed: the relay held
    // for it goes wherever the newer word arrives, and a guest hears nothing
    #[test]
    fn a_relay_is_withdrawn_by_a_newer_signed_word() {
        let (boxk, worker) = (SigningKey::from_bytes(&[2; 32]), SigningKey::from_bytes(&[1; 32]));
        let wk = worker.verifying_key().to_bytes();
        let key = boxk.verifying_key().to_bytes();
        let t = now();
        let mut book = Book::default();
        book.put(rec(&boxk, &worker, t - 20, t - 20, t - 20, SPEC));
        let withdrawn = rec(&boxk, &worker, t - 20, t - 5, 0, "");
        // read back from what a box hands out: no voucher needed
        let read = Record::from_json(&withdrawn.to_json(), &wk, t).unwrap();
        assert!(read.relay.as_ref().is_some_and(|r| r.spec.is_empty()));
        assert!(book.take(read));
        let mut boxes = vec![listed(key)];
        book.apply(&mut boxes);
        assert!(boxes[0].relay.is_none() && !boxes[0].addrs.is_empty());
        assert!(book.for_guest().records.is_empty());
        // an older relay passed on afterwards does not bring it back
        assert!(!book.take(rec(&boxk, &worker, t - 30, t - 15, t - 15, SPEC)));
        // a withdrawal claiming a relay was found reachable is no withdrawal
        let mut odd = withdrawn.to_json();
        odd["relay_ok"] = serde_json::json!(true);
        assert!(Record::from_json(&odd, &wk, t).unwrap().relay.is_none());
    }

    // a box's own record replaces what was held for it outright
    #[test]
    fn a_boxs_own_record_replaces_what_was_held() {
        let (boxk, worker) = (SigningKey::from_bytes(&[2; 32]), SigningKey::from_bytes(&[1; 32]));
        let t = now();
        let mut book = Book::default();
        book.put(rec(&boxk, &worker, t + 60, t + 60, t + 60, SPEC));
        let own = rec(&boxk, &worker, t, t, 0, "");
        book.put(own.clone());
        assert_eq!(book.records[&own.key], own);
    }
}

#[cfg(test)]
mod named_tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn name(by: &SigningKey, box_key: Key, home: &str, at: u64) -> Named {
        Named {
            box_key,
            home: home.into(),
            at,
            signer: by.verifying_key().to_bytes(),
            sig: by.sign(commonty_storage::locate::home_message(&box_key, home, at).as_bytes()).to_bytes(),
        }
    }

    // a name counts only as its signer signed it, not dated ahead, and only as
    // an opaque label; a forged or relabelled one is dropped wherever it comes
    // from (read, merged), so it can neither be invented nor override another
    #[test]
    fn names_are_checked_before_they_are_compared() {
        let dev = SigningKey::from_bytes(&[3; 32]);
        let t = now();
        let label = commonty_storage::homes::label(&[7; 32], "garage");
        assert!(!label.contains("garage") && label.len() == 32);
        let good = name(&dev, [1; 32], &label, t * 1000);
        assert!(named_ok(&good, t));
        let mut forged = good.clone();
        forged.home = commonty_storage::homes::label(&[7; 32], "attic");
        let ahead = name(&dev, [1; 32], &label, (t + AHEAD + 60) * 1000);
        let plain = name(&dev, [1; 32], "garage", t * 1000);
        for bad in [&forged, &ahead, &plain] {
            assert!(!named_ok(bad, t));
        }
        // a forged, newer name read from a book does not replace the good one
        let mut later = good.clone();
        later.at += 5;
        let v = json!({ "records": [], "homes": [], "named": [named_json(&good), named_json(&later), named_json(&ahead)] });
        let book = Book::from_json(&v, &[0; 32], t);
        assert_eq!(book.named, vec![good.clone()]);
        // nor merged in from another box
        let mut held = book.clone();
        held.merge(Book { records: BTreeMap::new(), homes: vec![], named: vec![later, ahead], ..Book::default() });
        assert_eq!(held.named, vec![good]);
    }
}
