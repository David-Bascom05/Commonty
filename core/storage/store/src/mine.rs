use crate::account::Account;
use crate::client::{Client, Drain};
use crate::codec::{Reader, Writer};
use crate::crypto::random_bytes;
use crate::crypto::{self, OVERHEAD};
use crate::keys::{verify, GenKeys, Key, KeySigner, Ring};
use crate::Error;
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};

// "This box is mine" (docs/design/accounts.md, Privacy): a record the owner
// signs and seals to its own devices. Every record has one length whoever
// owns the box and whatever it is called (the model's FixedLen,
// proofs/model/Accounts/BoxOwners.lean), and sits at the storage Worker under
// a random slot id that names neither the box nor the owner. Only the slot's
// key, derived from the owner's generation and the id, replaces or removes it.

const MAGIC: &[u8; 8] = b"CTYMINE1";
const CONTEXT_KEY: &str = "commonty storage 2026-12 box mine";
const CONTEXT_SLOT: &str = "commonty storage 2026-12 box mine slot";
const AAD: &[u8] = b"commonty box mine v1\0";
const SIGNED: &[u8] = b"commonty box mine signed v1\0";

pub const MOST_BOX: usize = 32;
pub const MOST_NAME: usize = 64;
// magic, flags, box (length and room), name (length and room), added, at
const BODY: usize = 8 + 1 + 1 + MOST_BOX + 1 + MOST_NAME + 8 + 8;
pub const PLAIN_LEN: usize = BODY + 32 + 64;
pub const SEALED_LEN: usize = PLAIN_LEN + OVERHEAD;

const REMOVED: u8 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mine {
    // the box's name in the fleet's repository (fleet/boxes/<name>.json)
    pub box_name: String,
    // what the owner calls it
    pub name: String,
    // when it was added to the account, and when this version was written
    pub added: u64,
    pub at: u64,
    // taken off the account: its pieces are moving elsewhere (`Client::drain`)
    pub removed: bool,
    pub signer: Key,
    pub signature: [u8; 64],
}

// the fleet's names for boxes: a-z, 0-9 and -, starting with a letter
pub fn check_box(name: &str) -> Result<(), Error> {
    let ok = !name.is_empty()
        && name.len() <= MOST_BOX
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && !name.ends_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(Error::Refused(format!("{name:?} is not a box's name")))
    }
}

// the owner's name for it: printable, up to 64 bytes
pub fn check_name(name: &str) -> Result<(), Error> {
    if name.trim().is_empty() || name.len() > MOST_NAME || name.chars().any(char::is_control) {
        return Err(Error::Refused(format!(
            "a box's name is 1 to {MOST_NAME} bytes of printable text"
        )));
    }
    Ok(())
}

fn padded(w: &mut Writer, s: &str, room: usize) {
    w.u8(s.len() as u8);
    w.raw(s.as_bytes());
    w.raw(&vec![0; room - s.len()]);
}

fn unpadded(r: &mut Reader<'_>, room: usize) -> Result<String, Error> {
    let n = r.u8()? as usize;
    let all = r.raw(room)?;
    if n > room || all[n..].iter().any(|b| *b != 0) {
        return Err(Error::Corrupt("box record"));
    }
    String::from_utf8(all[..n].to_vec()).map_err(|_| Error::Corrupt("box record"))
}

impl Mine {
    fn body(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(MAGIC);
        w.u8(if self.removed { REMOVED } else { 0 });
        padded(&mut w, &self.box_name, MOST_BOX);
        padded(&mut w, &self.name, MOST_NAME);
        w.u64(self.added);
        w.u64(self.at);
        w.buf
    }

    // the owner's key goes into what is signed, not into the record
    fn signed(&self, owner: &Key) -> Vec<u8> {
        [SIGNED, owner.as_slice(), &self.body(), &self.signer].concat()
    }

    pub fn sign(&mut self, owner: &Key, by: &dyn KeySigner) {
        self.signer = by.public();
        self.signature = by.sign(&self.signed(owner));
    }

    pub fn signed_by(&self, owner: &Key) -> bool {
        verify(&self.signer, &self.signed(owner), &self.signature)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = self.body();
        out.extend_from_slice(&self.signer);
        out.extend_from_slice(&self.signature);
        out
    }

    pub fn decode(b: &[u8]) -> Result<Mine, Error> {
        if b.len() != PLAIN_LEN {
            return Err(Error::Corrupt("box record"));
        }
        let mut r = Reader::new(b);
        if r.raw(8)? != MAGIC {
            return Err(Error::Corrupt("box record"));
        }
        let flags = r.u8()?;
        if flags & !REMOVED != 0 {
            return Err(Error::Corrupt("box record"));
        }
        let box_name = unpadded(&mut r, MOST_BOX)?;
        let name = unpadded(&mut r, MOST_NAME)?;
        let added = r.u64()?;
        let at = r.u64()?;
        let signer: Key = r
            .raw(32)?
            .try_into()
            .map_err(|_| Error::Corrupt("box record"))?;
        let signature: [u8; 64] = r
            .raw(64)?
            .try_into()
            .map_err(|_| Error::Corrupt("box record"))?;
        Ok(Mine {
            box_name,
            name,
            added,
            at,
            removed: flags & REMOVED != 0,
            signer,
            signature,
        })
    }
}

// The key a generation seals records under
pub fn record_key(g: &GenKeys) -> Key {
    blake3::derive_key(CONTEXT_KEY, &g.to_bytes())
}

// The slot's own key: only a device holding the generation can make it, and
// nothing ties two slots of one owner together
pub fn slot_key(g: &GenKeys, id: &Key) -> SigningKey {
    let k = record_key(g);
    SigningKey::from_bytes(&blake3::derive_key(
        CONTEXT_SLOT,
        &[k.as_slice(), id].concat(),
    ))
}

fn aad(id: &Key) -> Vec<u8> {
    [AAD, id.as_slice()].concat()
}

pub fn seal(g: &GenKeys, id: &Key, rec: &Mine) -> Result<Vec<u8>, Error> {
    let out = crypto::seal(&record_key(g), &aad(id), &rec.encode())?;
    debug_assert_eq!(out.len(), SEALED_LEN);
    Ok(out)
}

// A record at the Worker, opened by this device
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub id: Key,
    // the generation it is sealed under
    pub gen: u64,
    pub rec: Mine,
    // to be sealed and signed again: under an older generation, or signed by
    // a device the account no longer lists
    pub stale: bool,
}

// a sealed record as this device remembers it (`Client::mine_known`)
pub fn known_hash(sealed: &[u8]) -> Key {
    *blake3::hash(sealed).as_bytes()
}

// Every record this owner's devices can open, of those the Worker lists: each
// tried under every generation the ring holds, kept only when signed for this
// owner by its root or a device the account lists now. A record a device that
// has since left signed counts only if this device took it while that device
// was in (`known`, by hash of the sealed bytes): so a device that left, or a
// Worker replaying, cannot bring in one written after. Such a record is
// stale, to be sealed and signed again at once.
pub fn open_every(
    ring: &Ring,
    account: &Account,
    listed: &[(Key, Vec<u8>)],
    known: &BTreeSet<Key>,
) -> Vec<Opened> {
    let (current, _) = ring.current();
    let signers = if account.links.is_empty() {
        crate::keys::Signers::root(account.owner)
    } else {
        account.signers()
    };
    let mut out: Vec<Opened> = Vec::new();
    for (id, sealed) in listed {
        if sealed.len() != SEALED_LEN {
            continue;
        }
        let Some((gen, rec)) = ring.gens.iter().rev().find_map(|(g, keys)| {
            let plain = crypto::open(&record_key(keys), &aad(id), sealed).ok()?;
            Some((*g, Mine::decode(&plain).ok()?))
        }) else {
            continue;
        };
        if check_box(&rec.box_name).is_err() || !rec.signed_by(&account.owner) {
            continue;
        }
        let now_in = signers.accepts(&rec.signer);
        if !now_in && !known.contains(&known_hash(sealed)) {
            continue;
        }
        out.push(Opened {
            id: *id,
            gen,
            rec,
            stale: gen < current || !now_in,
        });
    }
    out
}

// For each box the newest record (two devices may have added it at once),
// oldest box first; and the records those replace
pub fn newest(all: Vec<Opened>) -> (Vec<Opened>, Vec<Opened>) {
    let mut kept: Vec<Opened> = Vec::new();
    let mut older = Vec::new();
    for o in all {
        match kept.iter_mut().find(|x| x.rec.box_name == o.rec.box_name) {
            Some(x) if (x.rec.at, x.id) < (o.rec.at, o.id) => older.push(std::mem::replace(x, o)),
            Some(_) => older.push(o),
            None => kept.push(o),
        }
    }
    kept.sort_by(|a, b| (a.rec.added, &a.rec.box_name).cmp(&(b.rec.added, &b.rec.box_name)));
    (kept, older)
}

pub fn open_all(
    ring: &Ring,
    account: &Account,
    listed: &[(Key, Vec<u8>)],
    known: &BTreeSet<Key>,
) -> Vec<Opened> {
    newest(open_every(ring, account, listed, known)).0
}

// A new record for `box_name`, signed by `by` for `owner`
pub fn record(
    owner: &Key,
    by: &dyn KeySigner,
    box_name: &str,
    name: &str,
    added: u64,
    at: u64,
) -> Result<Mine, Error> {
    check_box(box_name)?;
    check_name(name)?;
    let mut m = Mine {
        box_name: box_name.to_string(),
        name: name.to_string(),
        added,
        at,
        removed: false,
        signer: [0; 32],
        signature: [0; 64],
    };
    m.sign(owner, by);
    Ok(m)
}

// Where the records are kept (the storage Worker, commonty_storage_net::mine):
// every slot listed as (id, sealed bytes), and a slot put, replaced or
// removed (sealed None) by a request its key signs. `slot` is the key that
// may change it next.
pub trait Slots {
    fn list(&self) -> Result<Vec<(Key, Vec<u8>)>, String>;
    fn put(
        &self,
        by: SigningKey,
        id: &Key,
        slot: &Key,
        sealed: Option<&[u8]>,
    ) -> Result<(), String>;
}

/// One of the member's boxes, as the Hardware tab shows it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MyBox {
    /// the box's name in the fleet (`box-7f3a`)
    pub id: String,
    /// the member's own name for it
    pub name: String,
    /// when it was added to the account (seconds since 1970)
    pub added: u64,
    /// where this device's catalog has it, if it uses it
    pub place: Option<u64>,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// how often a device writes each of its records again, so the Worker keeps
// the slot (workers/storage/worker.js drops slots left alone, MINE_IDLE)
pub const REFRESH: u64 = 24 * 60 * 60;

// A record as this device last had it: its slot, and when this device last
// wrote it there. A record that goes from the Worker's list, or comes back
// older, is written again from here into a new slot: a device that left
// still holds its generation's slot keys and may delete or take a slot
// before it is sealed under the next generation
struct Kept {
    id: Key,
    touched: u64,
    rec: Mine,
}

fn kept(c: &Client) -> Vec<Kept> {
    let owner = c.owner();
    c.mine_kept()
        .lines()
        .filter_map(|line| {
            let mut it = line.split_whitespace();
            let id: Key = crate::stripe::unhex(it.next()?)?;
            let touched = it.next()?.parse().ok()?;
            let rec = Mine::decode(&hex_bytes(it.next()?)?).ok()?;
            rec.signed_by(&owner).then_some(Kept { id, touched, rec })
        })
        .collect()
}

fn hex_bytes(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

fn set_kept(c: &Client, all: &[Kept]) -> Result<(), String> {
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let text: String = all
        .iter()
        .map(|k| format!("{} {} {}\n", hex(&k.id), k.touched, hex(&k.rec.encode())))
        .collect();
    if text != c.mine_kept() {
        c.set_mine_kept(&text).map_err(err)?;
    }
    Ok(())
}

// `rec` in a new slot under the current generation
fn fresh_slot(c: &Client, slots: &dyn Slots, rec: &Mine) -> Result<(Key, Vec<u8>), String> {
    let id: Key = random_bytes().map_err(err)?;
    let (_, keys) = c.ring().current();
    let sealed = seal(keys, &id, rec).map_err(err)?;
    let key = slot_key(keys, &id);
    let me = key.verifying_key().to_bytes();
    slots.put(key, &id, &me, Some(&sealed))?;
    Ok((id, sealed))
}

// every record this device opens, those sealed under an older generation or
// signed by a device that left sealed and signed again by this one, those
// gone from the list written again from this device's copy, and each slot
// written again once a day
fn opened(c: &Client, slots: &dyn Slots) -> Result<Vec<Opened>, String> {
    let listed = slots.list()?;
    let known = c.mine_known();
    let had = kept(c);
    let now = c.now();
    let every = open_every(c.ring(), c.account(), &listed, &known);
    // what this device takes now with its signer in, and what it knew: the
    // records it may take from here on, whoever has left meanwhile
    let signers = c.signers();
    let mut taken: BTreeSet<Key> = listed
        .iter()
        .filter(|(id, _)| {
            every
                .iter()
                .any(|o| o.id == *id && signers.accepts(&o.rec.signer))
        })
        .map(|(_, sealed)| known_hash(sealed))
        .collect();
    taken.extend(
        listed
            .iter()
            .map(|(_, sealed)| known_hash(sealed))
            .filter(|h| known.contains(h)),
    );
    let (mut all, older) = newest(every);
    // a box added twice at once: the older slot goes
    for o in older {
        if let Ok(g) = c.ring().gen(o.gen) {
            let key = slot_key(g, &o.id);
            let me = key.verifying_key().to_bytes();
            let _ = slots.put(key, &o.id, &me, None);
        }
    }
    let mut touched: BTreeMap<Key, u64> = had.iter().map(|k| (k.id, k.touched)).collect();
    let current = c.ring().current().0;
    for o in all.iter_mut().filter(|o| o.stale) {
        let mut rec = o.rec.clone();
        rec.sign(&c.owner(), c.access().signer.as_ref());
        // a slot whose key a device that left has changed stays its; the
        // record moves to a new one
        let moved = match put(c, slots, o, &rec) {
            Ok(sealed) => Ok((o.id, sealed)),
            Err(_) => fresh_slot(c, slots, &rec),
        };
        if let Ok((id, sealed)) = moved {
            taken.insert(known_hash(&sealed));
            touched.insert(id, now);
            *o = Opened {
                id,
                gen: current,
                rec,
                stale: false,
            };
        }
    }
    // gone, or only an older one listed: written again from this device's copy
    for k in had {
        if all
            .iter()
            .any(|o| o.rec.box_name == k.rec.box_name && o.rec.at >= k.rec.at)
        {
            continue;
        }
        let mut rec = k.rec;
        rec.sign(&c.owner(), c.access().signer.as_ref());
        if let Ok((id, sealed)) = fresh_slot(c, slots, &rec) {
            taken.insert(known_hash(&sealed));
            touched.insert(id, now);
            let o = Opened {
                id,
                gen: current,
                rec,
                stale: false,
            };
            match all.iter_mut().find(|x| x.rec.box_name == o.rec.box_name) {
                Some(x) => *x = o,
                None => all.push(o),
            }
        }
    }
    // each slot written again, the same bytes, once a day; one first seen
    // here was just written by another device
    for o in &all {
        let last = *touched.entry(o.id).or_insert(now);
        if now.saturating_sub(last) < REFRESH {
            continue;
        }
        let Some((_, sealed)) = listed.iter().find(|(id, _)| *id == o.id) else {
            continue;
        };
        if let Ok(g) = c.ring().gen(o.gen) {
            let key = slot_key(g, &o.id);
            let me = key.verifying_key().to_bytes();
            if slots.put(key, &o.id, &me, Some(sealed)).is_ok() {
                touched.insert(o.id, now);
            }
        }
    }
    if taken != known {
        c.set_mine_known(&taken).map_err(err)?;
    }
    let keep: Vec<Kept> = all
        .iter()
        .map(|o| Kept {
            id: o.id,
            touched: touched.get(&o.id).copied().unwrap_or(0),
            rec: o.rec.clone(),
        })
        .collect();
    set_kept(c, &keep)?;
    Ok(all)
}

// `rec` into `o`'s slot, sealed under the current generation; the slot goes
// to that generation's key
fn put(c: &Client, slots: &dyn Slots, o: &Opened, rec: &Mine) -> Result<Vec<u8>, String> {
    let old = c.ring().gen(o.gen).map_err(err)?;
    let (_, now) = c.ring().current();
    let sealed = seal(now, &o.id, rec).map_err(err)?;
    let next = slot_key(now, &o.id).verifying_key().to_bytes();
    slots.put(slot_key(old, &o.id), &o.id, &next, Some(&sealed))?;
    Ok(sealed)
}

/// When each place's box was last added or taken off the account, and
/// whether it is off it, by the records this device holds (none asked for)
pub fn places_changed(c: &Client) -> std::collections::BTreeMap<u64, (u64, bool)> {
    let mut out = std::collections::BTreeMap::new();
    for k in kept(c) {
        let Some(place) = place_of(c, &k.rec.box_name) else { continue };
        let latest = out.entry(place).or_insert((k.rec.at, k.rec.removed));
        if k.rec.at > latest.0 {
            *latest = (k.rec.at, k.rec.removed);
        }
    }
    out
}

fn place_of(c: &Client, id: &str) -> Option<u64> {
    c.cat.boxes.iter().find(|b| b.name == id).map(|b| b.place)
}

fn shown(c: &Client, o: &Opened) -> MyBox {
    MyBox {
        id: o.rec.box_name.clone(),
        name: o.rec.name.clone(),
        added: o.rec.added,
        place: place_of(c, &o.rec.box_name),
    }
}

/// The member's boxes, oldest first, without those taken off the account
pub fn list_boxes(c: &Client, slots: &dyn Slots) -> Result<Vec<MyBox>, String> {
    Ok(opened(c, slots)?
        .iter()
        .filter(|o| !o.rec.removed)
        .map(|o| shown(c, o))
        .collect())
}

/// Boxes taken off the account that still keep pieces of this owner: to be
/// left on until those have moved
pub fn leaving(c: &Client, slots: &dyn Slots) -> Result<Vec<MyBox>, String> {
    let gone = opened(c, slots)?.iter().filter(|o| o.rec.removed).map(|o| shown(c, o)).collect::<Vec<_>>();
    Ok(gone.into_iter().filter(|b| b.place.is_some_and(|p| c.held_at(p) > 0)).collect())
}

/// Boxes taken off the account, settled as far as they can be now: left out
/// of placement and this owner's pieces drained off them. Their records stay,
/// marked removed, so no device of the account places a piece there again;
/// to anyone else they are records like any other. For each sync.
/// The Worker's list only ever adds to what is drained: a box leaves it only
/// for a record of it, signed and not removed, newer than its removal. A list
/// that leaves a record out, or brings back an older one, changes nothing
pub fn settle(c: &mut Client, slots: &dyn Slots) -> Result<Drain, String> {
    let all = opened(c, slots)?;
    let mut drained = c.drained.clone();
    for o in &all {
        let Some(p) = place_of(c, &o.rec.box_name) else {
            continue;
        };
        if o.rec.removed {
            let at = drained.entry(p).or_insert(o.rec.at);
            *at = (*at).max(o.rec.at);
        } else if drained.get(&p).is_some_and(|at| o.rec.at > *at) {
            drained.remove(&p);
        }
    }
    c.set_drained(drained.clone()).map_err(err)?;
    let mut total = Drain::default();
    for p in drained.into_keys() {
        let d = c.drain(p).map_err(err)?;
        total.moved += d.moved;
        total.waiting += d.waiting;
        total.no_room += d.no_room;
    }
    Ok(total)
}

/// Both: settled first, then listed
pub fn my_boxes(c: &mut Client, slots: &dyn Slots) -> Result<(Vec<MyBox>, Drain), String> {
    let d = settle(c, slots)?;
    Ok((list_boxes(c, slots)?, d))
}

/// Adds a box to the account under the member's own name for it: a new
/// record in a new slot, or one taken off before put back
pub fn add_box(c: &Client, slots: &dyn Slots, id: &str, name: &str) -> Result<MyBox, String> {
    let all = opened(c, slots)?;
    let now = c.now();
    if all.iter().any(|o| o.rec.box_name == id && !o.rec.removed) {
        return Err(format!("{id} is already on this account"));
    }
    let signer = c.access().signer;
    let mut rec = record(&c.owner(), signer.as_ref(), id, name, now, now).map_err(err)?;
    match all.iter().find(|o| o.rec.box_name == id) {
        Some(o) => {
            rec.at = now.max(o.rec.at + 1);
            rec.sign(&c.owner(), signer.as_ref());
            put(c, slots, o, &rec)?;
        }
        None => {
            fresh_slot(c, slots, &rec)?;
        }
    }
    Ok(MyBox {
        id: id.to_string(),
        name: name.to_string(),
        added: now,
        place: place_of(c, id),
    })
}

fn find(all: &[Opened], id: &str) -> Result<Opened, String> {
    all.iter()
        .find(|o| o.rec.box_name == id && !o.rec.removed)
        .cloned()
        .ok_or(format!("{id} is not one of this account's boxes"))
}

// `o`'s record changed by `change`, newer than it, signed by this device
fn replace(
    c: &Client,
    slots: &dyn Slots,
    o: &Opened,
    change: impl FnOnce(&mut Mine),
) -> Result<Mine, String> {
    let mut rec = o.rec.clone();
    change(&mut rec);
    rec.at = c.now().max(o.rec.at + 1);
    rec.sign(&c.owner(), c.access().signer.as_ref());
    put(c, slots, o, &rec)?;
    Ok(rec)
}

/// The member's own name for a box, changed: the record replaced by a new
/// one, sealed and signed again
pub fn rename_box(c: &Client, slots: &dyn Slots, id: &str, name: &str) -> Result<MyBox, String> {
    check_name(name).map_err(err)?;
    let o = find(&opened(c, slots)?, id)?;
    let rec = replace(c, slots, &o, |r| r.name = name.to_string())?;
    Ok(MyBox {
        id: rec.box_name,
        name: rec.name,
        added: rec.added,
        place: place_of(c, id),
    })
}

/// What the member's boxes give (docs/design/accounts.md, Storage limits):
/// each one's size as it last said it, for those this device reaches
pub fn contributed(c: &Client, boxes: &[MyBox]) -> u64 {
    boxes
        .iter()
        .filter_map(|b| c.store(b.place?))
        .filter_map(|s| s.space().ok())
        .map(|(_, total)| total)
        .fold(0u64, u64::saturating_add)
}

/// A box taken off the account (docs/design/storage.md, Removing a box): its
/// record says so at once, so every device of the account stops placing
/// pieces there (this one now); `settle`, at each sync, moves this owner's
/// pieces off it. Nothing is deleted that is not whole elsewhere. Adding the
/// box again puts it back
pub fn remove_box(c: &mut Client, slots: &dyn Slots, id: &str) -> Result<(), String> {
    let o = find(&opened(c, slots)?, id)?;
    let rec = replace(c, slots, &o, |r| r.removed = true)?;
    let mut drained = c.drained.clone();
    if let Some(p) = place_of(c, id) {
        drained.insert(p, rec.at);
    }
    c.set_drained(drained).map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Keys;

    fn ring_of(secrets: &[(u64, u8)]) -> Ring {
        let mut r = Ring::default();
        for (g, s) in secrets {
            r.gens.insert(*g, GenKeys::from_secret([7; 32], &[*s; 32]));
        }
        r
    }

    #[test]
    fn every_record_has_one_length() {
        let keys = Keys::from_master([1; 32]);
        let g = GenKeys::from_secret([7; 32], &[2; 32]);
        let short = record(&keys.owner(), keys.signer(), "a", "x", 0, 0).unwrap();
        let long = record(
            &keys.owner(),
            keys.signer(),
            &"b".repeat(32),
            &"é".repeat(32),
            u64::MAX,
            u64::MAX,
        )
        .unwrap();
        let mut gone = long.clone();
        gone.removed = true;
        for r in [&short, &long, &gone] {
            assert_eq!(r.encode().len(), PLAIN_LEN);
            assert_eq!(seal(&g, &[3; 32], r).unwrap().len(), SEALED_LEN);
            assert_eq!(Mine::decode(&r.encode()).unwrap(), *r);
        }
        assert!(record(&keys.owner(), keys.signer(), "a", &"x".repeat(65), 0, 0).is_err());
        assert!(record(&keys.owner(), keys.signer(), "A", "x", 0, 0).is_err());
        assert!(record(&keys.owner(), keys.signer(), "a", "tab\there", 0, 0).is_err());
    }

    #[test]
    fn only_this_owners_generations_open_it() {
        let keys = Keys::from_master([1; 32]);
        let mut account = Account::new(keys.owner());
        let ring = ring_of(&[(0, 2)]);
        let other = ring_of(&[(0, 9)]);
        let r = record(&keys.owner(), keys.signer(), "box-7f3a", "attic", 5, 5).unwrap();
        let listed = vec![([3; 32], seal(&ring.gens[&0], &[3; 32], &r).unwrap())];
        let mine = open_all(&ring, &account, &listed, &BTreeSet::new());
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].rec, r);
        assert!(!mine[0].stale);
        assert!(open_all(&other, &account, &listed, &BTreeSet::new()).is_empty());
        // moved to another slot, it no longer opens
        let moved = vec![([4; 32], listed[0].1.clone())];
        assert!(open_all(&ring, &account, &moved, &BTreeSet::new()).is_empty());
        // signed for another owner, it is not this owner's
        account.owner = [8; 32];
        assert!(open_all(&ring, &account, &listed, &BTreeSet::new()).is_empty());
    }

    #[test]
    fn an_older_generation_opens_and_is_stale() {
        let keys = Keys::from_master([1; 32]);
        let account = Account::new(keys.owner());
        let ring = ring_of(&[(0, 2), (1, 3)]);
        let r = record(&keys.owner(), keys.signer(), "box-1", "attic", 5, 5).unwrap();
        let listed = vec![([3; 32], seal(&ring.gens[&0], &[3; 32], &r).unwrap())];
        let mine = open_all(&ring, &account, &listed, &BTreeSet::new());
        assert_eq!((mine[0].gen, mine[0].stale), (0, true));
        // slot keys differ per generation and per slot
        let a = slot_key(&ring.gens[&0], &[3; 32]).verifying_key();
        assert_ne!(a, slot_key(&ring.gens[&1], &[3; 32]).verifying_key());
        assert_ne!(a, slot_key(&ring.gens[&0], &[4; 32]).verifying_key());
    }

    #[test]
    fn a_device_that_left_counts_only_for_what_was_taken_while_it_was_in() {
        let keys = Keys::from_master([1; 32]);
        let account = Account::new(keys.owner());
        let ring = ring_of(&[(0, 2), (1, 3)]);
        // a key the account does not list (now): a device that has left
        let gone = SigningKey::from_bytes(&[6; 32]);
        let r = record(&keys.owner(), &gone, "box-1", "attic", 5, 5).unwrap();
        let sealed = seal(&ring.gens[&0], &[3; 32], &r).unwrap();
        let listed = vec![([3; 32], sealed.clone())];
        // never taken: refused, whatever generation it is under
        assert!(open_all(&ring, &account, &listed, &BTreeSet::new()).is_empty());
        let newer = vec![([3; 32], seal(&ring.gens[&1], &[3; 32], &r).unwrap())];
        assert!(open_all(&ring, &account, &newer, &BTreeSet::new()).is_empty());
        // taken before it left: counted, and stale, to be signed again
        let known = BTreeSet::from([known_hash(&sealed)]);
        let o = open_all(&ring, &account, &listed, &known);
        assert_eq!((o.len(), o[0].stale), (1, true));
        // the same record sealed anew by it (other bytes) is not the one taken
        assert!(open_all(&ring, &account, &newer, &known).is_empty());
    }

    #[test]
    fn the_newest_record_of_a_box_wins() {
        let keys = Keys::from_master([1; 32]);
        let account = Account::new(keys.owner());
        let ring = ring_of(&[(0, 2)]);
        let g = &ring.gens[&0];
        let old = record(&keys.owner(), keys.signer(), "box-1", "old", 5, 5).unwrap();
        let new = record(&keys.owner(), keys.signer(), "box-1", "new", 5, 9).unwrap();
        let listed = vec![
            ([9; 32], seal(g, &[9; 32], &old).unwrap()),
            ([1; 32], seal(g, &[1; 32], &new).unwrap()),
        ];
        let mine = open_all(&ring, &account, &listed, &BTreeSet::new());
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].rec.name, "new");
    }

    #[test]
    fn a_changed_byte_is_not_a_record() {
        let keys = Keys::from_master([1; 32]);
        let account = Account::new(keys.owner());
        let ring = ring_of(&[(0, 2)]);
        let r = record(&keys.owner(), keys.signer(), "box-1", "attic", 5, 5).unwrap();
        let sealed = seal(&ring.gens[&0], &[3; 32], &r).unwrap();
        for i in [0, 30, SEALED_LEN - 1] {
            let mut bad = sealed.clone();
            bad[i] ^= 1;
            assert!(open_all(&ring, &account, &[([3; 32], bad)], &BTreeSet::new()).is_empty());
        }
        // signed by a key that is not the owner's nor a device's
        let stranger = SigningKey::from_bytes(&[5; 32]);
        let forged = record(&keys.owner(), &stranger, "box-1", "attic", 5, 5).unwrap();
        let listed = vec![([3; 32], seal(&ring.gens[&0], &[3; 32], &forged).unwrap())];
        assert!(open_all(&ring, &account, &listed, &BTreeSet::new()).is_empty());
    }
}
