use crate::codec::{Reader, Writer};
use crate::crypto;
use crate::keys::{seal_to, verify, GenKeys, Key, KeySigner, Ring, Signers};
use crate::Error;
use commonty_storage_core::account::{
    backed_from, chain_ok, may_replace, pinned, race_wins, root_at, vouched, Link as CoreLink,
};

// The owner's account on the boxes (`account`): a chain of signed links, each
// naming the devices after it and the owner key generation they share
// (docs/design/storage.md, Keys). Anyone holding only the owner's first root
// key, which names the account, can check it: the first link is that root's,
// every later one signed by the root in force or a device of the link before
// (core::account::chain_ok); a hand-over link moves the root to a new key
// (Replacing the recovery key). Boxes and the Worker take a device's records
// and requests only while the newest link lists it, the root's only from the
// root in force, and take a new chain only when it extends the one they hold.
pub const ACCOUNT: &str = "account";
// beside it on a box: the newest head it has taken (Account::head), kept even
// if the chain were lost, so an older chain is never taken after
pub const ACCOUNT_HEAD: &str = "account-head";

// opens what was sealed to one key: a device's, or the recovery key's
pub type Unseal<'a> = dyn Fn(&[u8]) -> Result<Vec<u8>, Error> + 'a;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: u64,
    pub name: String,
    // Ed25519: the device's records and requests
    pub sign: Key,
    // X25519: generations are sealed to it
    pub seal: Key,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sealed {
    pub to: Key,
    pub sealed: Vec<u8>,
}

// A hand-over: the new root and its own signature of the link (its holder
// made it), and the device of the link before that witnessed it, with its
// signature (the owner, not only a holder of the old key, made it)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandOver {
    pub root: Key,
    pub witness: Key,
    pub proof: [u8; 64],
    pub witnessed: [u8; 64],
}

// A checkpoint (docs/design/storage.md, Checkpoints): a link the root in
// force signs that also carries what the rules need of every link before it,
// so a chain can start from it and the links before are no longer read. Its
// generation is sealed to every device and the recovery half again, and the
// older generations' keys are sealed inside it, so data of any age opens
// from the checkpoint on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    // the root in force after it (its signer)
    pub root: Key,
    // the devices vouched for after it, sorted
    pub vouched: Vec<Key>,
    // every key that was ever the account's root, up to it, sorted
    pub roots: Vec<Key>,
    // every key that was ever one of its devices (signing keys), up to and
    // with it, sorted
    pub devices: Vec<Key>,
    // the generations before this link's, sealed under it (`archive_aad`):
    // each its number and its keys
    pub archive: Vec<u8>,
}

// A temporary device of a link (the Commonty USB, docs/design/device-backups.md,
// Signing in on a blank machine) and the time it goes: from then on boxes and
// the storage Worker refuse it by their own clocks, and the owner's next device
// to sync takes it out of the chain
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Temporary {
    pub sign: Key,
    pub until: u64,
}

// how long a temporary device is in, at most (accounts' TEMPORARY_LIFE)
pub const TEMPORARY_LIFE: u64 = 24 * 3600;
// a box's clock may be this far behind the device that added it
pub const TEMPORARY_SKEW: u64 = 600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub gen: u64,
    // the recovery key's X25519 half: the same in every link but a hand-over,
    // which names the new key's
    pub recovery: Key,
    pub devices: Vec<Member>,
    // this link's generation, sealed to devices that get it here: all of them
    // and the recovery key when the generation moves, a new device otherwise
    pub seals: Vec<Sealed>,
    // the generation before, sealed under this one's, when the generation moves
    pub prev: Vec<u8>,
    pub signer: Key,
    pub hand_over: Option<HandOver>,
    pub checkpoint: Option<Checkpoint>,
    // the account reached home-loss protection: once one link says so the
    // chain does for good (Account::protected), whatever boxes a device reaches
    pub protected: bool,
    // its temporary devices, sorted by key: each device it lists that a link
    // before listed keeps what that link said of it
    pub temporary: Vec<Temporary>,
    pub signature: [u8; 64],
}

// The chain from link `start` on: the whole chain when 0; otherwise its first
// link is a checkpoint and `before` the hash of the link before it, which
// that checkpoint's signature covers (as every link's covers the one before)
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Account {
    pub owner: Key,
    pub start: u64,
    pub before: [u8; 32],
    pub links: Vec<Link>,
}

const MAGIC: &[u8; 8] = b"CTYACCT1";
// a chain with a checkpoint: where it starts, and each link's kind before it
const MAGIC2: &[u8; 8] = b"CTYACCT2";
// a checkpoint's lists of every root and every device ever, and its
// archive's generations: far beyond a lifetime (a revoke a day for 100 years
// is 36,500), and a bound on what is decoded
pub const MOST_EVER: usize = 65_536;
// a generation in the archive: its number and its keys
const ARCHIVED: usize = 8 + 96;
pub const MOST_ARCHIVE: usize = MOST_EVER * ARCHIVED + 40;
// after a link's signer (and hand-over): the account is protected from here on
const PROTECTED: &[u8; 8] = b"PROTECT1";
// links in a chain: far more than a lifetime of devices and revokes, and a
// bound on the rule checks anyone can make a box run (they grow with the
// square of the links and the devices, and with the hand-overs)
pub const MOST_LINKS: usize = 1024;
// devices one link lists (the users service lists 32 ways at most)
pub const MOST_DEVICES: usize = 64;
// seals one link carries: its devices and its recovery half
pub const MOST_SEALS: usize = MOST_DEVICES + 1;
// a device's name, a sealed generation (a sealed box of 96 bytes: 144) and
// the generation before (sealed: 136), at most
pub const MOST_NAME: usize = 64;
pub const MOST_SEALED: usize = 160;
pub const MOST_PREV: usize = 160;
// the longest link, and so the longest account, these allow: what a box or
// the storage Worker must take whole (a hand-over link: 256 after the signer)
pub const MOST_LINK_BYTES: usize = 8 + 32 + 8 + MOST_DEVICES * (8 + 8 + MOST_NAME + 32 + 32) + 8
    + MOST_SEALS * (32 + 8 + MOST_SEALED) + 8 + MOST_PREV + 32 + 256 + PROTECTED.len();
pub const MOST_ACCOUNT_BYTES: usize = 8 + 32 + 8 + MOST_LINKS * (8 + MOST_LINK_BYTES);
// hand-overs in a chain: each costs a pass over the chain before it
pub const MOST_HAND_OVERS: usize = 32;
// links a device keeps free below MOST_LINKS: it does not follow a chain the
// root alone grew into them (`strips_vouched`)
pub const HEADROOM: usize = 256;
// device links in a row before the recovery key signs one: a stolen device
// cannot use up the devices' room
pub const DEVICE_RUN: usize = 10;

fn put_link_body(w: &mut Writer, l: &Link) {
    w.u64(l.gen);
    w.raw(&l.recovery);
    w.u64(l.devices.len() as u64);
    for d in &l.devices {
        w.u64(d.id);
        w.str(&d.name);
        w.raw(&d.sign);
        w.raw(&d.seal);
    }
    w.u64(l.seals.len() as u64);
    for s in &l.seals {
        w.raw(&s.to);
        w.bytes(&s.sealed);
    }
    w.bytes(&l.prev);
    w.raw(&l.signer);
    // a hand-over's new root, after the signer: a link without one is laid
    // out as before hand-overs existed
    if let Some(h) = &l.hand_over {
        w.raw(&h.root);
        w.raw(&h.witness);
    }
    // a checkpoint's state, after that: a link without one is laid out as
    // before checkpoints existed
    if let Some(c) = &l.checkpoint {
        w.raw(b"commonty checkpoint v1");
        w.raw(&c.root);
        for list in [&c.vouched, &c.roots, &c.devices] {
            w.u64(list.len() as u64);
            for k in list {
                w.raw(k);
            }
        }
        w.bytes(&c.archive);
    }
    if l.protected {
        w.raw(PROTECTED);
    }
    // its temporary devices, after that: a link without any is laid out as
    // before temporary devices existed
    if !l.temporary.is_empty() {
        w.raw(TEMPORARY_TAG);
        w.u64(l.temporary.len() as u64);
        for t in &l.temporary {
            w.raw(&t.sign);
            w.u64(t.until);
        }
    }
}

const TEMPORARY_TAG: &[u8; 21] = b"commonty temporary v1";

fn archive_aad(owner: &Key, gen: u64) -> Vec<u8> {
    let mut a = b"commonty generation archive ".to_vec();
    a.extend_from_slice(owner);
    a.extend_from_slice(&gen.to_le_bytes());
    a
}

fn sorted(mut v: Vec<Key>) -> Vec<Key> {
    v.sort();
    v.dedup();
    v
}

fn prev_aad(owner: &Key, gen: u64) -> Vec<u8> {
    let mut a = b"commonty previous generation ".to_vec();
    a.extend_from_slice(owner);
    a.extend_from_slice(&gen.to_le_bytes());
    a
}

impl Account {
    pub fn new(owner: Key) -> Account {
        Account {
            owner,
            start: 0,
            before: [0; 32],
            links: vec![],
        }
    }

    // how many links the chain has had, from its first: the links before a
    // checkpoint it starts from included
    pub fn len(&self) -> usize {
        self.start as usize + self.links.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    // the root the links here are checked from: the first root, or the root
    // the checkpoint this chain starts from names
    fn first(&self) -> Key {
        match self.links.first().and_then(|l| l.checkpoint.as_ref()) {
            Some(c) if self.start > 0 => c.root,
            _ => self.owner,
        }
    }

    // the checkpoint this chain starts from, if it starts from one
    pub fn base(&self) -> Option<&Checkpoint> {
        (self.start > 0).then(|| self.links.first().and_then(|l| l.checkpoint.as_ref())).flatten()
    }

    // links the rules see before this chain's own: one (the checkpoint's
    // state as a link, `core_links`) when it starts from a checkpoint
    fn off(&self) -> usize {
        usize::from(self.start > 0)
    }

    // what link `i` (here) signs: the owner, its place in the whole chain, the
    // link before (by hash) and itself
    fn signed(&self, i: usize, l: &Link) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(b"commonty account link v1");
        w.raw(&self.owner);
        w.u64(self.start + i as u64);
        let before = match i.checked_sub(1).and_then(|j| self.links.get(j)) {
            Some(p) => *blake3::hash(&link_bytes(p)).as_bytes(),
            None if self.start > 0 => self.before,
            None => [0; 32],
        };
        w.raw(&before);
        put_link_body(&mut w, l);
        w.buf
    }

    // A chain with no checkpoint is laid out as before checkpoints existed
    // (CTYACCT1), so boxes and Workers that predate them read it; one with
    // a checkpoint says where it starts and each link's kind (CTYACCT2)
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        let v2 = self.start > 0 || self.links.iter().any(|l| l.checkpoint.is_some() || !l.temporary.is_empty());
        w.raw(if v2 { MAGIC2 } else { MAGIC });
        w.raw(&self.owner);
        if v2 {
            w.u64(self.start);
            w.raw(&self.before);
        }
        w.u64(self.links.len() as u64);
        for l in &self.links {
            if v2 {
                let mut b = vec![
                    u8::from(l.hand_over.is_some())
                        | (u8::from(l.checkpoint.is_some()) << 1)
                        | (u8::from(l.protected) << 2)
                        | (u8::from(!l.temporary.is_empty()) << 3),
                ];
                b.extend(link_bytes(l));
                w.bytes(&b);
            } else {
                w.bytes(&link_bytes(l));
            }
        }
        w.buf
    }

    pub fn decode(b: &[u8]) -> Result<Account, Error> {
        let mut r = Reader::new(b);
        let v2 = match r.raw(8)? {
            m if m == MAGIC => false,
            m if m == MAGIC2 => true,
            _ => return Err(Error::Corrupt("not an account")),
        };
        let owner = r.hash()?;
        let (start, before) = if v2 { (r.u64()?, r.hash()?) } else { (0, [0; 32]) };
        let n = r.count(8)?;
        // a bound on what a box checks for anyone who offers a chain
        if n > MOST_LINKS {
            return Err(Error::Corrupt("account too long"));
        }
        let mut links = Vec::with_capacity(n);
        for _ in 0..n {
            let b = r.bytes()?;
            links.push(if v2 {
                let (kind, rest) = b.split_first().ok_or(Error::Corrupt("account link"))?;
                if *kind > 15 {
                    return Err(Error::Corrupt("account link: kind"));
                }
                get_link_as(rest, kind & 1 == 1, kind & 2 == 2, kind & 4 == 4, kind & 8 == 8)?
            } else {
                get_link(b)?
            });
        }
        if !r.done() {
            return Err(Error::Corrupt("account"));
        }
        if links.iter().filter(|l| l.hand_over.is_some()).count() > MOST_HAND_OVERS {
            return Err(Error::Corrupt("account: too many hand-overs"));
        }
        // a chain that starts after its first link starts from a checkpoint
        if start > 0 && links.first().is_none_or(|l| l.checkpoint.is_none()) {
            return Err(Error::Corrupt("account: starts from no checkpoint"));
        }
        Ok(Account { owner, start, before, links })
    }

    // The links as the rules see them. A chain that starts from a checkpoint
    // has its state put first as a link of its own, signed by its root and
    // listing the devices vouched for: the checkpoint after it (by the root,
    // so it vouches for no one it adds) leaves exactly those vouched, and the
    // root in force is its root (core::account::vouched, root_at)
    fn core_links(&self) -> Vec<CoreLink> {
        let base = self.base().map(|c| {
            let l = &self.links[0];
            CoreLink {
                signer: c.root,
                gen: if l.prev.is_empty() { l.gen } else { l.gen.saturating_sub(1) },
                devices: c.vouched.clone(),
                sealed_prev: false,
                hands_over: false,
                new_root: [0; 32],
                witness: [0; 32],
                recovery: l.recovery,
                device_seals: vec![],
                sealed_to: vec![],
            }
        });
        base.into_iter()
            .chain(self.links.iter().map(|l| CoreLink {
                signer: l.signer,
                gen: l.gen,
                devices: l.devices.iter().map(|d| d.sign).collect(),
                sealed_prev: !l.prev.is_empty(),
                hands_over: l.hand_over.is_some(),
                new_root: l.hand_over.as_ref().map_or([0; 32], |h| h.root),
                witness: l.hand_over.as_ref().map_or([0; 32], |h| h.witness),
                recovery: l.recovery,
                device_seals: l.devices.iter().map(|d| d.seal).collect(),
                sealed_to: l.seals.iter().map(|s| s.to).collect(),
            }))
            .collect()
    }

    // every signature good (a hand-over's by both roots), and the chain the
    // owner's by the core's rule: who signs, generations, recovery halves,
    // seals and hand-overs
    // The signatures first: they cost one pass, and nobody without the keys
    // gets a box to run the rule checks, which cost more
    pub fn valid(&self) -> bool {
        self.links.iter().enumerate().all(|(i, l)| {
            let msg = self.signed(i, l);
            verify(&l.signer, &msg, &l.signature)
                && l.hand_over.as_ref().is_none_or(|h| {
                    verify(&h.root, &msg, &h.proof) && verify(&h.witness, &msg, &h.witnessed)
                })
        }) && chain_ok(&self.first(), &self.core_links())
            && self.room_ok()
            && self.checkpoints_ok()
            && self.temporary_ok()
    }

    // Temporary devices: each is one its link lists, once; a device a link
    // before listed keeps what that link said of it (made neither lasting nor
    // longer); a link a temporary device signs only takes itself away; and no
    // temporary device witnesses a hand-over. So it grants nothing here either
    fn temporary_ok(&self) -> bool {
        let of = |l: &Link, k: &Key| l.temporary.iter().find(|t| t.sign == *k).map(|t| t.until);
        for (i, l) in self.links.iter().enumerate() {
            let listed: Vec<Key> = l.devices.iter().map(|d| d.sign).collect();
            if l.temporary.windows(2).any(|w| w[0].sign >= w[1].sign)
                || l.temporary.iter().any(|t| !listed.contains(&t.sign))
            {
                return false;
            }
            let Some(prev) = i.checked_sub(1).map(|j| &self.links[j]) else { continue };
            if prev.devices.iter().any(|d| listed.contains(&d.sign) && of(prev, &d.sign) != of(l, &d.sign)) {
                return false;
            }
            if of(prev, &l.signer).is_some() {
                let rest: Vec<Key> = prev.devices.iter().map(|d| d.sign).filter(|k| *k != l.signer).collect();
                let mut now = listed.clone();
                now.sort();
                let mut want = rest;
                want.sort();
                if now != want || l.hand_over.is_some() || l.checkpoint.is_some() {
                    return false;
                }
            }
            if l.hand_over.as_ref().is_some_and(|h| of(prev, &h.witness).is_some()) {
                return false;
            }
        }
        true
    }

    // the temporary devices of the newest link
    pub fn temporary(&self) -> &[Temporary] {
        self.last().map_or(&[], |l| &l.temporary)
    }

    // whether `sign` is a temporary device of the newest link whose time is
    // up by `now`
    pub fn expired(&self, sign: &Key, now: u64) -> bool {
        self.temporary().iter().any(|t| t.sign == *sign && t.until <= now)
    }

    // who signs for the owner at `now`: its root and devices, less the
    // temporary devices whose time is up
    pub fn signers_at(&self, now: u64) -> Signers {
        let mut s = self.signers();
        s.devices.retain(|d| !self.expired(d, now));
        s
    }

    // Whether a box whose clock says `now` takes the temporary devices the
    // links after the first `held` add: none says it lasts past a day from
    // now, give or take the clocks' difference
    pub fn temporary_fresh(&self, held: usize, now: u64) -> bool {
        let most = now.saturating_add(TEMPORARY_LIFE + TEMPORARY_SKEW);
        self.links.iter().enumerate().skip(held).all(|(i, l)| {
            let before: Vec<Key> = i
                .checked_sub(1)
                .map(|j| self.links[j].devices.iter().map(|d| d.sign).collect())
                .unwrap_or_default();
            l.temporary.iter().all(|t| before.contains(&t.sign) || t.until <= most)
        })
    }

    // what `devices`, in a link after the newest, carry of the newest's
    // temporary devices
    fn carried(&self, devices: &[Member]) -> Vec<Temporary> {
        self.temporary()
            .iter()
            .filter(|t| devices.iter().any(|d| d.sign == t.sign))
            .copied()
            .collect()
    }

    // Every checkpoint is the root's, carries the state the links before it
    // make (on from the checkpoint this chain starts from, if any) and seals
    // its generation to each of its devices and its recovery half; the one
    // this chain starts from, which nothing here comes before, is taken for
    // its root's word and only checked to agree with itself. After a
    // checkpoint, no device is a key that was ever a root, and no hand-over
    // names a key that was ever a root or a device
    fn checkpoints_ok(&self) -> bool {
        let (mut roots, mut ever) = match self.base() {
            Some(c) => (c.roots.clone(), c.devices.clone()),
            None => (vec![self.owner], vec![]),
        };
        for (i, l) in self.links.iter().enumerate() {
            let sealed: Vec<Key> = l.seals.iter().map(|s| s.to).collect();
            if l.devices.iter().any(|d| roots.contains(&d.sign)) {
                return false;
            }
            if let Some(h) = &l.hand_over {
                if roots.contains(&h.root) || ever.contains(&h.root) {
                    return false;
                }
                roots.push(h.root);
            }
            ever.extend(l.devices.iter().map(|d| d.sign));
            let Some(c) = &l.checkpoint else { continue };
            let all_sealed = l.devices.iter().map(|d| d.seal).chain([l.recovery]).all(|k| sealed.contains(&k));
            let shape = l.hand_over.is_none()
                && c.root == l.signer
                && c.vouched == sorted(c.vouched.clone())
                && c.roots == sorted(c.roots.clone())
                && c.devices == sorted(c.devices.clone())
                && c.roots.contains(&c.root)
                && all_sealed;
            if !shape {
                return false;
            }
            if i == 0 && self.start > 0 {
                // the base: its own word, but consistent
                let listed: Vec<Key> = l.devices.iter().map(|d| d.sign).collect();
                if !c.vouched.iter().all(|k| listed.contains(k)) || !listed.iter().all(|k| c.devices.contains(k)) {
                    return false;
                }
                continue;
            }
            if i == 0 {
                // the first link of a whole chain is no checkpoint
                return false;
            }
            let state_ok = l.signer == self.root_at(i)
                && c.vouched == sorted(self.vouched_at(i + 1))
                && c.roots == sorted(roots.clone())
                && c.devices == sorted(ever.clone());
            if !state_ok {
                return false;
            }
        }
        true
    }

    // device links since the root last signed one: at DEVICE_RUN, a device
    // signs no more until the recovery key does
    pub fn device_run(&self) -> usize {
        let mut root = self.first();
        let mut run = 0;
        for (i, l) in self.links.iter().enumerate() {
            if i > 0 {
                // a hand-over starts the count again, a device's included
                run = if l.signer == root || l.hand_over.is_some() { 0 } else { run + 1 };
            }
            if let Some(h) = &l.hand_over {
                root = h.root;
            }
        }
        run
    }

    // The last HEADROOM links below MOST_LINKS are the root's alone, and a
    // device's link changes something (the generation, or the devices): a
    // stolen device never fills the chain so that no revoke or hand-over
    // can follow it
    fn room_ok(&self) -> bool {
        // the root in force, followed in one pass
        let mut root = self.first();
        let mut run = 0;
        let keys = |ds: &[Member]| {
            let mut k = ds.iter().map(|d| (d.sign, d.seal)).collect::<Vec<_>>();
            k.sort();
            k
        };
        for (i, l) in self.links.iter().enumerate() {
            // protection is never taken back
            if i > 0 && self.links[i - 1].protected && !l.protected {
                return false;
            }
            if i > 0 {
                // the root's link, or a hand-over (a device's is taken only
                // where the users log holds its new root, server.rs)
                if l.signer == root || l.hand_over.is_some() {
                    run = 0;
                } else {
                    let prev = &self.links[i - 1];
                    run += 1;
                    // below the root's headroom, changing something, and at
                    // most DEVICE_RUN in a row before the root signs again
                    if i >= MOST_LINKS - HEADROOM
                        || run > DEVICE_RUN
                        || (l.gen == prev.gen && keys(&l.devices) == keys(&prev.devices)
                            && !(l.protected && !prev.protected))
                    {
                        return false;
                    }
                }
            }
            if let Some(h) = &l.hand_over {
                root = h.root;
            }
        }
        true
    }

    // the root in force: the last one handed over to, or the first
    pub fn root(&self) -> Key {
        self.root_at(self.links.len())
    }

    // the root in force for link `i` (here): after the links before it
    pub fn root_at(&self, i: usize) -> Key {
        root_at(&self.first(), &self.core_links(), i + self.off())
    }

    // the devices a vouched device brought in (core::account::vouched)
    pub fn vouched(&self) -> Vec<Key> {
        self.vouched_at(self.links.len())
    }

    // the same, after the links here before `i`
    fn vouched_at(&self, i: usize) -> Vec<Key> {
        vouched(&self.first(), &self.core_links(), i + self.off())
    }

    // Whether a vouched device holding `held` (`me` its key) does not follow
    // this chain: it goes on from `held` with no device vouched for there taking
    // part (the root alone: an old recovery key), and takes away every
    // vouched device, or this device while vouched, or leaves fewer than
    // HEADROOM links below MOST_LINKS. The device keeps its own chain and
    // answers with a hand-over from it, which wins the race.
    pub fn strips_vouched(&self, held: &Account, me: &Key) -> bool {
        // only a vouched device can answer with a hand-over that wins: any
        // other follows the chain
        if self.owner != held.owner || !held.vouched().contains(me) {
            return false;
        }
        // compared from one start: a chain that cannot be (it leaves before
        // a checkpoint the other starts from) is followed by nobody anyway
        let Some((theirs, held)) = aligned(self, held) else {
            return false;
        };
        let (this, held) = (&theirs, &held);
        if this.links.len() <= this.common(held) {
            return false;
        }
        let common = this.common(held);
        let v0 = held.vouched_at(common);
        if backed_from(&this.core_links(), common + this.off(), &v0) {
            return false;
        }
        let left = this.vouched();
        let all_gone = !v0.iter().any(|k| left.contains(k));
        let me_gone = this.member(me).is_none();
        let full = this.links.len() > MOST_LINKS - HEADROOM;
        all_gone || me_gone || full
    }

    // links here up to and including the last hand-over, or the checkpoint
    // this chain starts from
    pub fn pinned(&self) -> usize {
        pinned(&self.core_links()).saturating_sub(self.off()).max(self.off())
    }

    pub fn last(&self) -> Option<&Link> {
        self.links.last()
    }

    pub fn gen(&self) -> u64 {
        self.last().map_or(0, |l| l.gen)
    }

    pub fn devices(&self) -> &[Member] {
        self.last().map_or(&[], |l| &l.devices)
    }

    pub fn signers(&self) -> Signers {
        Signers {
            owner: self.owner,
            root: Some(self.root()),
            devices: self.devices().iter().map(|d| d.sign).collect(),
        }
    }

    /// Every key that was ever a root or a device of the account: who may
    /// have signed a record that boxes still hold
    pub fn signers_ever(&self) -> Signers {
        let mut devices = Vec::new();
        for l in &self.links {
            devices.extend(l.devices.iter().map(|d| d.sign));
            devices.extend(l.hand_over.iter().map(|h| h.root));
            devices.extend(l.checkpoint.iter().flat_map(|c| c.roots.iter().chain(&c.devices)));
        }
        Signers { owner: self.owner, root: Some(self.owner), devices: sorted(devices) }
    }

    pub fn member(&self, sign: &Key) -> Option<&Member> {
        self.devices().iter().find(|d| d.sign == *sign)
    }

    // How long this chain was with the link that took device `id` off it last.
    // None when it is listed, or no link here tells (a checkpoint after it)
    pub fn dropped_at(&self, id: u64) -> Option<usize> {
        let has = |l: &Link| l.devices.iter().any(|d| d.id == id);
        if self.last().is_some_and(has) {
            return None;
        }
        let i = self.links.windows(2).rposition(|w| has(&w[0]) && !has(&w[1]))?;
        Some(self.len() - self.links.len() + i + 2)
    }

    // whether this chain is `other` with links added (or the same), from
    // whichever starts later
    pub fn extends(&self, other: &Account) -> bool {
        self.owner == other.owner
            && self.len() >= other.len()
            && aligned(self, other).is_some_and(|(a, b)| {
                a.links.len() >= b.links.len() && a.links.iter().zip(&b.links).all(|(x, y)| same_link(x, y))
            })
    }

    // how many links (here) this chain shares with `other`, from the same
    // start: a link is what its signer signed, so a copy signed again
    // (another signature over the same link) is the same link and never a fork
    pub fn common(&self, other: &Account) -> usize {
        if self.start != other.start || self.before != other.before {
            return 0;
        }
        self.links
            .iter()
            .zip(&other.links)
            .take_while(|(a, b)| same_link(a, b))
            .count()
    }

    // The devices `before` lists that this chain no longer does and the
    // root took out: all of them when this chain does not extend `before` (a
    // take-back; a checkpoint hides the links behind it, so it counts the
    // same), else those a link the root in force signed dropped. A device's
    // own revoke is not among them
    pub fn root_removed(&self, before: &Account) -> Vec<Key> {
        let gone: Vec<Key> = before.devices().iter().map(|d| d.sign).filter(|k| self.member(k).is_none()).collect();
        if gone.is_empty() || !self.extends(before) {
            return gone;
        }
        let Some((a, b)) = aligned(self, before) else { return gone };
        let mut prev: Vec<Key> = b.devices().iter().map(|d| d.sign).collect();
        let mut out: Vec<Key> = Vec::new();
        for (i, l) in a.links.iter().enumerate().skip(b.links.len()) {
            if l.signer == a.root_at(i) {
                out.extend(prev.iter().filter(|k| !l.devices.iter().any(|d| d.sign == **k)));
            }
            prev = l.devices.iter().map(|d| d.sign).collect();
        }
        gone.into_iter().filter(|k| out.contains(k)).collect()
    }

    // The same chain from link `start` on, which must be a checkpoint: the
    // links before it are left out, and nothing it says changes
    pub fn rebased(&self, start: u64) -> Option<Account> {
        let i = usize::try_from(start.checked_sub(self.start)?).ok()?;
        if i == 0 {
            return Some(self.clone());
        }
        self.links.get(i)?.checkpoint.as_ref()?;
        Some(Account {
            owner: self.owner,
            start,
            before: *blake3::hash(&link_bytes(&self.links[i - 1])).as_bytes(),
            links: self.links[i..].to_vec(),
        })
    }

    // Whether a holder of `held` takes this chain instead (core::account::
    // may_replace): it must be the same owner's and valid, and extend `held`
    // or be a longer branch the root in force signed off it, after the last
    // hand-over `held` holds.
    pub fn replaces(&self, held: &Account) -> bool {
        self.valid() && self.replaces_valid(held)
    }

    // `replaces`, for a chain already found valid (a box checks it once,
    // before its lock)
    pub fn replaces_valid(&self, held: &Account) -> bool {
        self.replaces_anchored(held, None)
    }

    // `replaces_valid`, where `anchor` is the root in force the checked
    // users log holds for this account (its signed head's word), if known.
    // A chain from a checkpoint the holder cannot line up with its own (the
    // links between are not here) is taken only when that checkpoint is
    // signed by the root in force in the chain held or by the anchor, and
    // goes further: anyone can make a key and sign a checkpoint with it, so
    // length alone never decides.
    pub fn replaces_anchored(&self, held: &Account, anchor: Option<&Key>) -> bool {
        if self.owner != held.owner {
            return false;
        }
        let Some((this, held_from)) = aligned(self, held) else {
            return self.base_anchored(held, anchor) && self.start as usize >= held.len() && self.len() > held.len();
        };
        this.replaces_aligned(&held_from)
    }

    // Whether this chain's start is one the holder of `held` (or of nothing)
    // can stand on: the first root's own first link, or a checkpoint whose
    // root, or the root in force at this chain's head, is a root the holder
    // trusts: the root in force in `held`, or `anchor` (the users log's root,
    // or the recovery key a device was set up with). A root in force other
    // than the checkpoint's signed a hand-over in this chain (valid() checks
    // its proof over the links before), so it vouches for them.
    pub fn base_anchored(&self, held: &Account, anchor: Option<&Key>) -> bool {
        match self.base() {
            None => true,
            Some(c) => {
                let trusted = |k: &Key| (!held.links.is_empty() && *k == held.root()) || anchor == Some(k);
                trusted(&c.root) || trusted(&self.root())
            }
        }
    }

    // what link `i` here signs (for tests and fixtures that make links by hand)
    #[doc(hidden)]
    pub fn link_message(&self, i: usize, l: &Link) -> Vec<u8> {
        self.signed(i, l)
    }

    // whether two chains line up from one start (the checkpoint the later starts from)
    pub fn aligns_with(&self, other: &Account) -> bool {
        aligned(self, other).is_some()
    }

    fn replaces_aligned(&self, held: &Account) -> bool {
        let off = self.off();
        let common = self.common(held);
        let by_root = self
            .links
            .get(common)
            .is_some_and(|l| l.signer == self.root_at(common));
        // two hand-overs racing from one old root (core::account::race_wins)
        let race = race_wins(&self.first(), &held.core_links(), &self.core_links(), common + off);
        // a chain that drops the protection mark never replaces one holding it
        self.owner == held.owner
            && (self.protected() || !held.protected())
            && may_replace(
                held.links.len() as u64,
                self.links.len() as u64,
                common as u64,
                by_root,
                held.pinned() as u64,
                race,
            )
    }

    // the newest link, as a box remembers it apart from the chain: how many
    // links, and the last one's id (what its signer signed)
    pub fn head(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u64(self.len() as u64);
        w.raw(&self.links.last().map_or([0; 32], link_id));
        w.buf
    }

    // whether a head names this chain's newest link
    pub fn is_head(&self, head: &[u8]) -> bool {
        self.reaches(head) && head_len(head) == Some(self.len())
    }

    // whether this chain has the link a head names (it extends that chain);
    // a head kept before links had ids names the link's bytes
    pub fn reaches(&self, head: &[u8]) -> bool {
        let mut r = Reader::new(head);
        let (Ok(n), Ok(h)) = (r.u64(), r.hash()) else {
            return false;
        };
        match (n as usize).checked_sub(1) {
            None => true,
            // before the checkpoint this chain starts from: the root that
            // signed the checkpoint went past it
            Some(i) if i < self.start as usize => true,
            Some(i) => self.links.get(i - self.start as usize).is_some_and(|l| {
                link_id(l) == h || *blake3::hash(&link_bytes(l)).as_bytes() == h
            }),
        }
    }

    // A new link, signed: `devices` after it, at generation `gen`. When the
    // generation moves, `keys` is the new one, sealed to every device and the
    // recovery key, with `prev` (the one before) sealed under it; otherwise
    // the generation is sealed to the devices in `fresh` only.
    #[allow(clippy::too_many_arguments)]
    pub fn append(
        &mut self,
        signer: &dyn KeySigner,
        gen: u64,
        recovery: Key,
        devices: Vec<Member>,
        keys: &GenKeys,
        prev: Option<&GenKeys>,
        fresh: &[Key],
    ) -> Result<(), Error> {
        self.append_temporary(signer, gen, recovery, devices, &[], keys, prev, fresh)
    }

    // The same, with `added` temporary devices among the new ones; the
    // temporary devices of the newest link still listed stay as they were
    #[allow(clippy::too_many_arguments)]
    pub fn append_temporary(
        &mut self,
        signer: &dyn KeySigner,
        gen: u64,
        recovery: Key,
        devices: Vec<Member>,
        added: &[Temporary],
        keys: &GenKeys,
        prev: Option<&GenKeys>,
        fresh: &[Key],
    ) -> Result<(), Error> {
        let mut devices = devices;
        devices.sort_by_key(|d| d.sign);
        devices.dedup_by(|a, b| a.sign == b.sign);
        let moved = self.last().is_none_or(|l| l.gen != gen);
        let mut to: Vec<Key> = if moved {
            devices.iter().map(|d| d.seal).chain([recovery]).collect()
        } else {
            fresh.to_vec()
        };
        to.sort();
        to.dedup();
        let seals = to
            .iter()
            .map(|t| {
                Ok(Sealed {
                    to: *t,
                    sealed: seal_to(t, &keys.to_bytes())?,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let prev = match prev {
            Some(p) if moved => {
                crypto::seal(&keys.wrap(), &prev_aad(&self.owner, gen), &p.to_bytes())?
            }
            _ => vec![],
        };
        let carried = self.carried(&devices);
        let mut temporary: Vec<Temporary> =
            added.iter().filter(|t| carried.iter().all(|c| c.sign != t.sign)).copied().collect();
        temporary.extend(carried);
        temporary.sort_by_key(|t| t.sign);
        let mut link = Link {
            gen,
            recovery,
            devices,
            seals,
            prev,
            signer: signer.public(),
            hand_over: None,
            checkpoint: None,
            protected: self.protected(),
            temporary,
            signature: [0; 64],
        };
        link.signature = signer.sign(&self.signed(self.links.len(), &link));
        self.push_checked(link)
    }

    // whether any link says the account reached home-loss protection
    pub fn protected(&self) -> bool {
        self.links.iter().any(|l| l.protected)
    }

    // A link saying the account reached protection: the last link's devices
    // and generation again, signed by one of them, with nothing sealed
    pub fn mark_protected(&mut self, signer: &dyn KeySigner) -> Result<(), Error> {
        if self.protected() {
            return Ok(());
        }
        let last = self.last().ok_or(Error::Refused("no account to mark".into()))?.clone();
        let mut link = Link {
            gen: last.gen,
            recovery: last.recovery,
            devices: last.devices,
            seals: vec![],
            prev: vec![],
            signer: signer.public(),
            hand_over: None,
            checkpoint: None,
            protected: true,
            temporary: last.temporary.clone(),
            signature: [0; 64],
        };
        link.signature = signer.sign(&self.signed(self.links.len(), &link));
        self.push_checked(link)
    }

    fn push_checked(&mut self, link: Link) -> Result<(), Error> {
        self.links.push(link);
        if !self.valid() {
            self.links.pop();
            return Err(Error::Refused(
                "that change is not one this signer may make".into(),
            ));
        }
        Ok(())
    }

    // The hand-over to a new root (docs/design/storage.md, Replacing the
    // recovery key): signed by the root in force (`old`), by the new one and
    // by a device of the account (`witness`), at the next generation, `keys`,
    // sealed to every device and the new recovery half alone, with the
    // generation before sealed under it.
    #[allow(clippy::too_many_arguments)]
    pub fn hand_over(
        &mut self,
        old: &dyn KeySigner,
        new: &dyn KeySigner,
        witness: &dyn KeySigner,
        new_recovery: Key,
        keys: &GenKeys,
        prev: &GenKeys,
    ) -> Result<(), Error> {
        self.hand_over_signed(Some(old), new, witness, new_recovery, keys, prev)
    }

    // The same with no old root: the witness, a vouched device, signs it
    // (core::account::device_hands_over), for a lost recovery key replaced
    // after the users log's wait
    pub fn hand_over_by_device(
        &mut self,
        new: &dyn KeySigner,
        me: &dyn KeySigner,
        new_recovery: Key,
        keys: &GenKeys,
        prev: &GenKeys,
    ) -> Result<(), Error> {
        self.hand_over_signed(None, new, me, new_recovery, keys, prev)
    }

    #[allow(clippy::too_many_arguments)]
    fn hand_over_signed(
        &mut self,
        old: Option<&dyn KeySigner>,
        new: &dyn KeySigner,
        witness: &dyn KeySigner,
        new_recovery: Key,
        keys: &GenKeys,
        prev: &GenKeys,
    ) -> Result<(), Error> {
        // the new generation goes to the vouched devices only: a device the
        // root alone (an old key) listed gets nothing new. With none vouched
        // (every device lost, the recovery key alone) the witness alone stays.
        let v = self.vouched();
        let me = witness.public();
        let devices: Vec<Member> = self
            .devices()
            .iter()
            .filter(|d| if v.is_empty() { d.sign == me } else { v.contains(&d.sign) })
            .cloned()
            .collect();
        let gen = self.gen().checked_add(1).ok_or(Error::Refused(
            "no generation is left after this one".into(),
        ))?;
        let mut to: Vec<Key> = devices
            .iter()
            .map(|d| d.seal)
            .chain([new_recovery])
            .collect();
        to.sort();
        to.dedup();
        let seals = to
            .iter()
            .map(|t| {
                Ok(Sealed {
                    to: *t,
                    sealed: seal_to(t, &keys.to_bytes())?,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let prev = crypto::seal(&keys.wrap(), &prev_aad(&self.owner, gen), &prev.to_bytes())?;
        let temporary = self.carried(&devices);
        let mut link = Link {
            gen,
            recovery: new_recovery,
            devices,
            seals,
            prev,
            signer: old.map_or(witness.public(), |o| o.public()),
            hand_over: Some(HandOver {
                root: new.public(),
                witness: witness.public(),
                proof: [0; 64],
                witnessed: [0; 64],
            }),
            checkpoint: None,
            protected: self.protected(),
            temporary,
            signature: [0; 64],
        };
        let msg = self.signed(self.links.len(), &link);
        link.signature = match old {
            Some(o) => o.sign(&msg),
            None => witness.sign(&msg),
        };
        if let Some(h) = link.hand_over.as_mut() {
            h.proof = new.sign(&msg);
            h.witnessed = witness.sign(&msg);
        }
        self.push_checked(link)
    }

    // The same chain with every link from `from` on signed by the root
    // instead: what they say (devices, generations, seals) unchanged, so no key
    // changes; boxes take it over any branch that leaves this chain at or
    // after `from` once it is longer (core::account::may_replace). `from` is
    // after the last hand-over, so `root` is the root in force for them all.
    pub fn resigned_from(&self, from: usize, root: &dyn KeySigner) -> Account {
        let mut out = Account {
            owner: self.owner,
            start: self.start,
            before: self.before,
            links: self.links[..from.min(self.links.len())].to_vec(),
        };
        for l in self.links.iter().skip(from) {
            let mut l = l.clone();
            l.signer = root.public();
            l.signature = root.sign(&out.signed(out.links.len(), &l));
            out.links.push(l);
        }
        out
    }

    // every key that was a root, and every device key, in the links here
    // before `i` (and before the checkpoint this chain starts from)
    fn ever_before(&self, i: usize) -> (Vec<Key>, Vec<Key>) {
        let (mut roots, mut ever) = match self.base() {
            Some(c) => (c.roots.clone(), c.devices.clone()),
            None => (vec![self.owner], vec![]),
        };
        for l in self.links.iter().take(i) {
            if let Some(h) = &l.hand_over {
                roots.push(h.root);
            }
            ever.extend(l.devices.iter().map(|d| d.sign));
        }
        (sorted(roots), sorted(ever))
    }

    // A checkpoint (docs/design/storage.md, Checkpoints), signed by the root
    // in force: the devices and generation as they are, the generation sealed
    // again to each device and the recovery half, and every older generation
    // of `ring` (whoever signs holds them all: the recovery key opens every
    // one) sealed inside it. Then `compacted` is the chain from it.
    pub fn checkpoint(&mut self, root: &dyn KeySigner, ring: &Ring) -> Result<(), Error> {
        let last = self.last().cloned().ok_or(Error::Refused("an account with no links has nothing to keep".into()))?;
        let keys = ring.gens.get(&last.gen).ok_or(Error::Refused("this generation's keys are not here".into()))?;
        let mut plain = Vec::new();
        for (g, k) in ring.gens.range(..last.gen) {
            plain.extend_from_slice(&g.to_le_bytes());
            plain.extend_from_slice(&k.to_bytes());
        }
        let archive = if plain.is_empty() {
            vec![]
        } else {
            crypto::seal(&keys.wrap(), &archive_aad(&self.owner, last.gen), &plain)?
        };
        let mut to: Vec<Key> = last.devices.iter().map(|d| d.seal).chain([last.recovery]).collect();
        to.sort();
        to.dedup();
        let seals = to
            .iter()
            .map(|t| Ok(Sealed { to: *t, sealed: seal_to(t, &keys.to_bytes())? }))
            .collect::<Result<Vec<_>, Error>>()?;
        let i = self.links.len();
        let (roots, mut devices) = self.ever_before(i);
        devices.extend(last.devices.iter().map(|d| d.sign));
        let mut link = Link {
            gen: last.gen,
            recovery: last.recovery,
            devices: last.devices.clone(),
            seals,
            prev: vec![],
            signer: root.public(),
            hand_over: None,
            checkpoint: Some(Checkpoint {
                root: root.public(),
                vouched: sorted(self.vouched()),
                roots,
                devices: sorted(devices),
                archive,
            }),
            // a compacted chain keeps the mark: it starts from this link
            protected: self.protected(),
            temporary: last.temporary.clone(),
            signature: [0; 64],
        };
        link.signature = root.sign(&self.signed(i, &link));
        self.push_checked(link)
    }

    // The chain from its newest checkpoint on: what boxes keep and readers
    // start from; the links before it are no longer read
    pub fn compacted(&self) -> Account {
        let at = self.links.iter().rposition(|l| l.checkpoint.is_some()).unwrap_or(0);
        self.rebased(self.start + at as u64).unwrap_or_else(|| self.clone())
    }

    // whether a checkpoint is due: the chain here past half of what a box
    // takes, or of the hand-overs (the app asks for the recovery key then)
    pub fn checkpoint_due(&self) -> bool {
        self.links.len() > MOST_LINKS / 2 || self.links.iter().filter(|l| l.hand_over.is_some()).count() > MOST_HAND_OVERS / 2
    }

    // The generations whoever holds `unseal` (a device's key, or the recovery
    // key) can open: the newest one sealed to `me`, and every older one
    // through the chain of previous generations.
    pub fn ring(&self, me: &Key, unseal: &Unseal<'_>) -> Ring {
        let mut ring = Ring::default();
        let newest = self
            .links
            .iter()
            .filter_map(|l| {
                let s = l.seals.iter().find(|s| s.to == *me)?;
                let k = GenKeys::from_bytes(&unseal(&s.sealed).ok()?).ok()?;
                Some((l.gen, k))
            })
            .max_by_key(|(g, _)| *g);
        let Some((mut g, mut keys)) = newest else {
            return ring;
        };
        loop {
            ring.gens.insert(g, keys.clone());
            // a checkpoint at this generation carries every one before it
            if let Some(l) = self.links.iter().find(|l| l.gen == g && l.checkpoint.as_ref().is_some_and(|c| !c.archive.is_empty())) {
                let c = l.checkpoint.as_ref().map(|c| c.archive.as_slice()).unwrap_or_default();
                if let Ok(plain) = crypto::open(&keys.wrap(), &archive_aad(&self.owner, g), c) {
                    for e in plain.chunks_exact(ARCHIVED) {
                        let older = u64::from_le_bytes(e[..8].try_into().unwrap_or_default());
                        if let (true, Ok(k)) = (older < g, GenKeys::from_bytes(&e[8..])) {
                            ring.gens.entry(older).or_insert(k);
                        }
                    }
                }
            }
            // the link that moved to generation g carries the one before it
            let Some(i) = self
                .links
                .iter()
                .position(|l| l.gen == g && !l.prev.is_empty())
            else {
                break;
            };
            let l = &self.links[i];
            // always down (a valid chain seals only when it moves up): a
            // crafted chain that does not cannot make this loop
            let Some(before) = i
                .checked_sub(1)
                .map(|j| self.links[j].gen)
                .filter(|b| *b < g)
            else {
                break;
            };
            let Ok(plain) = crypto::open(&keys.wrap(), &prev_aad(&self.owner, g), &l.prev) else {
                break;
            };
            let Ok(k) = GenKeys::from_bytes(&plain) else {
                break;
            };
            g = before;
            keys = k;
        }
        ring
    }
}

fn head_len(head: &[u8]) -> Option<usize> {
    Reader::new(head).u64().ok().map(|n| n as usize)
}

// a link's id: what its signer signed, without the signatures
fn link_id(l: &Link) -> [u8; 32] {
    let mut w = Writer::default();
    put_link_body(&mut w, l);
    *blake3::hash(&w.buf).as_bytes()
}

fn same_link(a: &Link, b: &Link) -> bool {
    link_id(a) == link_id(b)
}

fn link_bytes(l: &Link) -> Vec<u8> {
    let mut w = Writer::default();
    put_link_body(&mut w, l);
    if let Some(h) = &l.hand_over {
        w.raw(&h.proof);
        w.raw(&h.witnessed);
    }
    w.raw(&l.signature);
    w.buf
}

// a link as chains before checkpoints laid it out: a hand-over told by its length
fn get_link(b: &[u8]) -> Result<Link, Error> {
    get_link_with(b, None)
}

// a link of a chain that says each link's kind
fn get_link_as(b: &[u8], hand_over: bool, checkpoint: bool, protected: bool, temporary: bool) -> Result<Link, Error> {
    get_link_with(b, Some((hand_over, checkpoint, protected, temporary)))
}

fn get_link_with(b: &[u8], kind: Option<(bool, bool, bool, bool)>) -> Result<Link, Error> {
    let mut r = Reader::new(b);
    let gen = r.u64()?;
    let recovery = r.hash()?;
    let n = r.count(80)?;
    if n > MOST_DEVICES {
        return Err(Error::Corrupt("account link: too many devices"));
    }
    let mut devices = Vec::with_capacity(n);
    for _ in 0..n {
        devices.push(Member {
            id: r.u64()?,
            name: {
                let name = r.string()?;
                if name.len() > MOST_NAME {
                    return Err(Error::Corrupt("account link: device name too long"));
                }
                name
            },
            sign: r.hash()?,
            seal: r.hash()?,
        });
    }
    let n = r.count(40)?;
    if n > MOST_SEALS {
        return Err(Error::Corrupt("account link: too many seals"));
    }
    let mut seals = Vec::with_capacity(n);
    for _ in 0..n {
        let to = r.hash()?;
        let sealed = r.bytes()?.to_vec();
        if sealed.len() > MOST_SEALED {
            return Err(Error::Corrupt("account link: seal too long"));
        }
        seals.push(Sealed { to, sealed });
    }
    let prev = r.bytes()?.to_vec();
    if prev.len() > MOST_PREV {
        return Err(Error::Corrupt("account link: generation before too long"));
    }
    let signer = r.hash()?;
    // after the signer: the signature alone, or a hand-over's new root and
    // witness, their signatures and the signature; with the kind said, a
    // checkpoint's state after the hand-over's keys; the protection mark last
    // (8 bytes), told by the kind or, without one, by the length
    let (has_hand_over, has_checkpoint, protected, has_temporary) = match kind {
        Some(k) => k,
        None => match r.left() {
            64 => (false, false, false, false),
            72 => (false, false, true, false),
            256 => (true, false, false, false),
            264 => (true, false, true, false),
            _ => return Err(Error::Corrupt("account link")),
        },
    };
    let keys = if has_hand_over { Some((r.hash()?, r.hash()?)) } else { None };
    let checkpoint = if has_checkpoint {
        if r.raw(22)? != b"commonty checkpoint v1" {
            return Err(Error::Corrupt("account link: checkpoint"));
        }
        let root = r.hash()?;
        let mut lists = Vec::with_capacity(3);
        for most in [MOST_DEVICES, MOST_EVER, MOST_EVER] {
            let n = r.count(32)?;
            if n > most {
                return Err(Error::Corrupt("account link: checkpoint too long"));
            }
            let mut v = Vec::with_capacity(n);
            for _ in 0..n {
                v.push(r.hash()?);
            }
            lists.push(v);
        }
        let archive = r.bytes()?.to_vec();
        if archive.len() > MOST_ARCHIVE {
            return Err(Error::Corrupt("account link: archive too long"));
        }
        let devices = lists.pop().unwrap_or_default();
        let roots = lists.pop().unwrap_or_default();
        let vouched = lists.pop().unwrap_or_default();
        Some(Checkpoint { root, vouched, roots, devices, archive })
    } else {
        None
    };
    if protected && r.raw(PROTECTED.len())? != PROTECTED {
        return Err(Error::Corrupt("account link"));
    }
    let mut temporary = Vec::new();
    if has_temporary {
        if r.raw(TEMPORARY_TAG.len())? != TEMPORARY_TAG {
            return Err(Error::Corrupt("account link: temporary devices"));
        }
        let n = r.count(40)?;
        if n == 0 || n > MOST_DEVICES {
            return Err(Error::Corrupt("account link: temporary devices"));
        }
        for _ in 0..n {
            temporary.push(Temporary { sign: r.hash()?, until: r.u64()? });
        }
    }
    let hand_over = match keys {
        None => None,
        Some((root, witness)) => {
            let mut sig = || -> Result<[u8; 64], Error> {
                r.raw(64)?
                    .try_into()
                    .map_err(|_| Error::Corrupt("signature"))
            };
            let proof = sig()?;
            let witnessed = sig()?;
            Some(HandOver {
                root,
                witness,
                proof,
                witnessed,
            })
        }
    };
    let signature: [u8; 64] = r
        .raw(64)?
        .try_into()
        .map_err(|_| Error::Corrupt("signature"))?;
    if !r.done() {
        return Err(Error::Corrupt("account link"));
    }
    Ok(Link {
        gen,
        recovery,
        devices,
        seals,
        prev,
        signer,
        hand_over,
        checkpoint,
        protected,
        temporary,
        signature,
    })
}

// Two chains of one owner from one start: the one that starts earlier taken
// from the checkpoint the other starts from (both as they are when they
// start alike). None when that cannot be: the earlier does not reach that
// checkpoint, or holds another link there
fn aligned(a: &Account, b: &Account) -> Option<(Account, Account)> {
    let start = a.start.max(b.start);
    let (a2, b2) = (a.rebased(start), b.rebased(start));
    let (x, y) = (a2?, b2?);
    // from a checkpoint: the same one, after the same link
    let same = start == 0
        || x.links.is_empty()
        || y.links.is_empty()
        || (x.before == y.before && same_link(&x.links[0], &y.links[0]));
    same.then_some((x, y))
}

// whether a device takes a chain a box holds over its own: by the boxes' rule,
// and only when it differs
// the owner is this device's own (from init, the recovery key or the join
// answer), never one a box names: a chain of another owner, however valid,
// is never taken (valid() checks the first link is that owner's root)
pub fn newer(mine: &Account, theirs: &Account) -> bool {
    newer_anchored(mine, theirs, None)
}

// `newer`, with the root the users log holds for the account (`anchor`):
// a chain from a checkpoint is taken only from a root this device already
// stands on (its own chain's, or the anchor), never for its length
pub fn newer_anchored(mine: &Account, theirs: &Account, anchor: Option<&Key>) -> bool {
    theirs.owner == mine.owner
        && theirs != mine
        && theirs.valid()
        && (mine.links.is_empty() && theirs.base_anchored(mine, anchor) || theirs.replaces_anchored(mine, anchor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{FileDeviceKey, Keys};

    fn dev(n: u8) -> (FileDeviceKey, Member) {
        let k = FileDeviceKey::from_secret([n; 32]);
        let m = Member {
            id: n as u64,
            name: format!("d{n}"),
            sign: k.public(),
            seal: crate::keys::DeviceKey::seal_public(&k),
        };
        (k, m)
    }

    // The fork the security review found: a box that missed a revoke takes a
    // link the revoked device signs on the chain it holds. Every other box
    // holds the revoke and refuses the branch; the lagging box refuses the
    // revoke until the owner takes the account back with the recovery key, a
    // longer branch the root signed; no replay of either older chain is taken.
    // What a box decodes is bounded before any check runs: devices and seals
    // per link, hand-overs per chain; and a chain whose first signature is bad
    // is refused before the rule checks
    // A device may add the protection mark and nothing else; a later link
    // without it, by a device or the root, is refused; a chain without it
    // never replaces one holding it
    #[test]
    fn a_device_marks_protection_and_nobody_takes_it_back() {
        let root = Keys::generate().unwrap();
        let g0 = root.gen0();
        let (laptop, lm) = dev(1);
        let mut a = Account::new(root.owner());
        a.append(root.signer(), 0, root.recovery_public(), vec![lm.clone()], &g0, None, &[]).unwrap();
        let before = a.clone();
        assert!(!a.protected());
        a.mark_protected(&laptop).unwrap();
        assert!(a.protected() && a.valid());
        let back = Account::decode(&a.encode()).unwrap();
        assert!(back.protected() && back.valid());
        assert!(a.replaces(&before) && !before.replaces(&a));
        // a second mark changes nothing: refused as any empty device link
        let mut again = a.clone();
        let mut l = again.links.last().unwrap().clone();
        l.signature = laptop.sign(&again.signed(again.links.len(), &l));
        assert!(again.push_checked(l).is_err());
        // true to false: refused whoever signs it
        for signer in [&laptop as &dyn KeySigner, root.signer()] {
            let mut dropped = a.clone();
            let mut l = dropped.links.last().unwrap().clone();
            l.protected = false;
            l.signer = signer.public();
            l.devices = vec![lm.clone()];
            l.signature = signer.sign(&dropped.signed(dropped.links.len(), &l));
            assert!(dropped.push_checked(l).is_err());
        }
        // links appended later keep the mark
        let (_, pm) = dev(2);
        let fresh = [pm.seal];
        a.append(&laptop, 0, root.recovery_public(), vec![lm, pm], &g0, None, &fresh).unwrap();
        assert!(a.links.last().unwrap().protected);
        // a checkpoint keeps it, and so does the chain compacted from there
        // (CTYACCT2, the mark in each link's kind)
        let mut ring = Ring::default();
        ring.gens.insert(0, g0.clone());
        a.checkpoint(root.signer(), &ring).unwrap();
        let c = a.compacted();
        assert!(c.protected() && c.valid());
        let back = Account::decode(&c.encode()).unwrap();
        assert!(back.protected() && back.valid() && back.links.len() == c.links.len());
    }

    #[test]
    fn a_box_checks_only_bounded_chains_and_signatures_first() {
        let root = Keys::generate().unwrap();
        let g0 = root.gen0();
        let (_, lm) = dev(1);
        let mut a = Account::new(root.owner());
        a.append(root.signer(), 0, root.recovery_public(), vec![lm.clone()], &g0, None, &[]).unwrap();
        assert!(Account::decode(&a.encode()).is_ok());
        let mut many = a.clone();
        many.links[0].devices = (0..=MOST_DEVICES as u64).map(|i| Member { id: i, ..lm.clone() }).collect();
        assert!(Account::decode(&many.encode()).is_err());
        let mut hands = a.clone();
        let mut h = a.links[0].clone();
        h.hand_over = Some(HandOver { root: [3; 32], witness: lm.sign, proof: [0; 64], witnessed: [0; 64] });
        for _ in 0..=MOST_HAND_OVERS {
            hands.links.push(h.clone());
        }
        assert!(Account::decode(&hands.encode()).is_err());
        // the longest chain a box decodes, every signature bad: refused at the first
        let mut long = a.clone();
        let mut l = a.links[0].clone();
        l.signature = [0; 64];
        l.devices = (0..MOST_DEVICES as u64).map(|i| Member { id: i, sign: [i as u8 + 10; 32], ..lm.clone() }).collect();
        long.links = vec![l; MOST_LINKS];
        let back = Account::decode(&long.encode()).unwrap();
        let t = std::time::Instant::now();
        assert!(!back.valid());
        assert!(t.elapsed() < std::time::Duration::from_millis(200), "{:?}", t.elapsed());
    }

    // A link signed again (another signature over the same link, which its
    // signer can always make) is the same link: a box holding the copy takes
    // the owner's chain that goes on from the original, and the head the box
    // keeps names either
    // A device fills no chain: a link of its that changes nothing, or one in
    // the last HEADROOM below MOST_LINKS, is refused
    #[test]
    fn a_device_fills_no_chain() {
        let root = Keys::generate().unwrap();
        let g0 = root.gen0();
        let rec = root.recovery_public();
        let (laptop, lm) = dev(1);
        let mut a = Account::new(root.owner());
        a.append(root.signer(), 0, rec, vec![lm.clone()], &g0, None, &[]).unwrap();
        assert!(a.clone().append(&laptop, 0, rec, vec![lm.clone()], &g0, None, &[]).is_err(), "a link that changes nothing");
        // a device's link in the root's headroom is refused (the room rule
        // alone, on links copied to that length)
        let (_, pm) = dev(2);
        let mut added = a.clone();
        added.append(&laptop, 0, rec, vec![lm.clone(), pm], &g0, None, &[]).unwrap();
        let mut long = a.clone();
        long.links = vec![a.links[0].clone(); MOST_LINKS - HEADROOM];
        long.links.push(added.links[1].clone());
        assert!(!long.room_ok());
        long.links.remove(0);
        assert!(long.room_ok(), "one below the headroom");
        // at most DEVICE_RUN device links in a row; the root's link starts again
        let mut run = a.clone();
        let mut prev = g0.clone();
        for g in 1..=DEVICE_RUN as u64 {
            let next = crate::keys::GenKeys::from_secret([g as u8; 32], &root.owner());
            run.append(&laptop, g, rec, vec![lm.clone()], &next, Some(&prev), &[]).unwrap();
            prev = next;
        }
        let g = DEVICE_RUN as u64 + 1;
        let next = crate::keys::GenKeys::from_secret([200; 32], &root.owner());
        assert_eq!(run.device_run(), DEVICE_RUN);
        assert!(run.clone().append(&laptop, g, rec, vec![lm.clone()], &next, Some(&prev), &[]).is_err());
        run.append(root.signer(), g, rec, vec![lm.clone()], &next, Some(&prev), &[]).unwrap();
        assert_eq!(run.device_run(), 0);
        let after = crate::keys::GenKeys::from_secret([201; 32], &root.owner());
        run.append(&laptop, g + 1, rec, vec![lm.clone()], &after, Some(&next), &[]).unwrap();
    }

    // The longest link the bounds allow is MOST_LINK_BYTES and decodes; the
    // longest account fits a frame a box takes
    #[test]
    fn the_longest_link_fits_its_bound() {
        let m = |i: u64| Member { id: i, name: "n".repeat(MOST_NAME), sign: [i as u8; 32], seal: [i as u8; 32] };
        let l = Link {
            gen: 1,
            recovery: [1; 32],
            devices: (0..MOST_DEVICES as u64).map(m).collect(),
            seals: (0..MOST_SEALS).map(|i| Sealed { to: [i as u8; 32], sealed: vec![7; MOST_SEALED] }).collect(),
            prev: vec![9; MOST_PREV],
            signer: [2; 32],
            hand_over: Some(HandOver { root: [3; 32], witness: [4; 32], proof: [5; 64], witnessed: [6; 64] }),
            checkpoint: None,
            protected: true,
            temporary: vec![],
            signature: [8; 64],
        };
        let b = link_bytes(&l);
        assert_eq!(b.len(), MOST_LINK_BYTES);
        assert_eq!(MOST_LINK_BYTES, 22736, "the storage Worker's bound, too");
        assert!(get_link(&b).is_ok());
        let mut long = l.clone();
        long.devices[0].name.push('x');
        assert!(get_link(&link_bytes(&long)).is_err());
        const { assert!(MOST_ACCOUNT_BYTES + 4096 < 30 << 20, "a whole account fits a box's frame") };
    }

    #[test]
    fn a_link_signed_again_is_the_same_link() {
        let root = Keys::generate().unwrap();
        let g0 = root.gen0();
        let rec = root.recovery_public();
        let (laptop, lm) = dev(1);
        let (_, pm) = dev(2);
        let (_, tm) = dev(3);
        let mut a = Account::new(root.owner());
        a.append(root.signer(), 0, rec, vec![lm.clone()], &g0, None, &[]).unwrap();
        a.append(&laptop, 0, rec, vec![lm.clone(), pm.clone()], &g0, None, &[]).unwrap();
        let mut twin = a.clone();
        let last = twin.links.len() - 1;
        twin.links[last].signature[0] ^= 1;
        assert_eq!(a.common(&twin), a.links.len());
        assert!(a.is_head(&twin.head()) && twin.is_head(&a.head()));
        let mut next = a.clone();
        next.append(&laptop, 0, rec, vec![lm.clone(), pm.clone(), tm.clone()], &g0, None, &[]).unwrap();
        assert!(next.extends(&twin) && next.replaces(&twin));
        // a head kept before links had ids still names the link
        let mut old_head = Writer::default();
        old_head.u64(a.links.len() as u64);
        old_head.raw(blake3::hash(&link_bytes(&a.links[last])).as_bytes());
        assert!(a.is_head(&old_head.buf) && next.reaches(&old_head.buf));
    }

    #[test]
    fn a_revoked_device_cannot_win_with_a_branch_of_its_own() {
        let root = Keys::generate().unwrap();
        let g0 = root.gen0();
        let rec = root.recovery_public();
        let (laptop, lm) = dev(1);
        let (phone, pm) = dev(2);
        let (extra, xm) = dev(3);
        let mut base = Account::new(root.owner());
        base.append(
            root.signer(),
            0,
            rec,
            vec![lm.clone(), pm.clone()],
            &g0,
            None,
            &[],
        )
        .unwrap();
        let g1 = GenKeys::from_secret(g0.naming, &[5; 32]);
        let mut revoked = base.clone();
        revoked
            .append(&laptop, 1, rec, vec![lm.clone()], &g1, Some(&g0), &[])
            .unwrap();
        // after the revoke the phone signs nothing that extends it
        let mut after = revoked.clone();
        assert!(after
            .append(
                &phone,
                1,
                rec,
                vec![lm.clone(), pm.clone()],
                &g1,
                None,
                &[pm.seal]
            )
            .is_err());
        // its own branch off the old head, adding a device of its own
        let mut thief = base.clone();
        thief
            .append(
                &phone,
                0,
                rec,
                vec![lm.clone(), pm.clone(), xm.clone()],
                &g0,
                None,
                &[xm.seal],
            )
            .unwrap();
        let _ = extra;
        assert!(
            !thief.replaces(&revoked),
            "a box holding the revoke refuses the branch"
        );
        assert!(
            thief.replaces(&base),
            "a box that missed the revoke takes it"
        );
        assert!(!revoked.replaces(&thief), "and then refuses the revoke");
        assert!(
            !base.replaces(&revoked) && !base.replaces(&thief),
            "nothing older goes back"
        );
        // the root takes it back: a longer branch off the common prefix
        let mut back = base.clone();
        back.append(root.signer(), 1, rec, vec![lm.clone()], &g1, Some(&g0), &[])
            .unwrap();
        assert!(!back.replaces(&thief), "not longer: refused");
        back.append(root.signer(), 1, rec, vec![lm.clone()], &g1, None, &[])
            .unwrap();
        assert!(back.replaces(&thief) && back.replaces(&revoked));
        assert!(!thief.replaces(&back) && !revoked.replaces(&back));
        // the head a box keeps names exactly the chain it took
        assert!(revoked.reaches(&base.head()) && !thief.reaches(&revoked.head()));
    }

    // Checkpoints (docs/design/storage.md, Checkpoints): an account far past
    // the old caps (1024 links, 32 hand-overs) stays valid from its newest
    // checkpoint; every generation stays readable from it by the devices and
    // the recovery key; a device revoked before a checkpoint gets no
    // generation at or after it; a box holding the whole chain, an older
    // checkpoint's or none takes the newer one, never the other way
    #[test]
    fn an_account_past_the_old_caps_lives_on_from_its_checkpoints() {
        let mut root = Keys::from_master([7; 32]);
        let first = root.owner();
        let (laptop, lm) = dev(1);
        let (_, pm) = dev(2);
        let g0 = root.gen0();
        let mut a = Account::new(first);
        a.append(root.signer(), 0, root.recovery_public(), vec![lm.clone(), pm.clone()], &g0, None, &[]).unwrap();
        let whole_held = a.clone();
        let mut ring = Ring::default();
        ring.gens.insert(0, g0.clone());
        let mut prev = g0.clone();
        let mut g = 0u64;
        let mut old_box = a.clone();
        let (mut hand_overs, mut round) = (0, 0);
        while a.len() < 3 * MOST_LINKS || hand_overs < MOST_HAND_OVERS + 8 {
            round += 1;
            // devices change the generation (the phone revoked in the first),
            // then the root signs before their run is out
            for _ in 0..DEVICE_RUN {
                g += 1;
                let next = GenKeys::from_secret(prev.naming, blake3::hash(&g.to_le_bytes()).as_bytes());
                let rec = a.last().unwrap().recovery;
                a.append(&laptop, g, rec, vec![lm.clone()], &next, Some(&prev), &[]).unwrap();
                ring.gens.insert(g, next.clone());
                prev = next;
            }
            if round % 2 == 0 {
                // a hand-over, witnessed by the laptop
                g += 1;
                let new = Keys::from_master(*blake3::hash(&[&g.to_le_bytes()[..], b"root"].concat()).as_bytes());
                let next = GenKeys::from_secret(prev.naming, &[round as u8; 32]);
                a.hand_over(root.signer(), new.signer(), &laptop, new.recovery_public(), &next, &prev).unwrap();
                ring.gens.insert(g, next.clone());
                prev = next;
                root = new;
                hand_overs += 1;
            } else {
                let devices = a.devices().to_vec();
                let rec = a.last().unwrap().recovery;
                a.append(root.signer(), g, rec, devices, &prev, None, &[]).unwrap();
            }
            // one long run of links, then shorter ones: every link added checks
            // the whole chain again
            if round >= 40 && round % 5 == 0 {
                a.checkpoint(root.signer(), &ring).unwrap();
                let c = a.compacted();
                assert!(c.valid(), "the chain from its checkpoint checks");
                // a box holding an older chain takes it at the root the users
                // log holds (the root moved since: alone, it would not)
                assert!(c.replaces_anchored(&old_box, Some(&root.owner())), "a box holding an older chain takes it");
                assert!(!c.replaces(&old_box) || old_box.root() == root.owner());
                assert!(!old_box.replaces(&c) && !whole_held.replaces(&c), "never back");
                old_box = c.clone();
                a = c;
            }
        }
        assert!(a.len() > 3 * MOST_LINKS);
        assert!(a.links.len() < MOST_LINKS / 2);
        let back = Account::decode(&a.encode()).unwrap();
        assert_eq!(back, a);
        assert!(back.valid());
        // from nothing, it is taken only from the root the users log holds
        // (the checkpoint's): anyone can make a key and sign a checkpoint
        let cp_root = back.base().unwrap().root;
        assert!(!newer(&Account::new(first), &back));
        assert!(newer_anchored(&Account::new(first), &back, Some(&cp_root)));
        assert!(!newer_anchored(&Account::new(first), &back, Some(&[9; 32])));
        // every generation readable from the checkpoint: the laptop's and the
        // recovery key's rings open generation 0 (data from the first day)
        let lring = back.ring(&lm.seal, &|b| crate::keys::DeviceKey::unseal(&laptop, b));
        assert_eq!(lring.gens.len() as u64, g + 1);
        assert!(lring.gens[&0].to_bytes() == g0.to_bytes());
        let rring = back.ring(&root.recovery_public(), &|b| root.unseal(b));
        assert_eq!(rring.gens.len() as u64, g + 1);
        // the phone, revoked before any checkpoint, is sealed nothing here
        assert!(back.links.iter().all(|l| l.seals.iter().all(|s| s.to != pm.seal)));
        // a checkpoint that lies about who is vouched for is refused by a
        // holder of the links before it; one a device signs, by everyone
        let mut lie = back.clone();
        lie.checkpoint(root.signer(), &ring).unwrap();
        let last = lie.links.len() - 1;
        if let Some(c) = lie.links[last].checkpoint.as_mut() {
            c.vouched.clear();
        }
        let lie = lie.resigned_from(last, root.signer());
        assert!(!lie.valid());
        let mut by_device = back.clone();
        assert!(by_device.checkpoint(&laptop, &ring).is_err());
    }

    // The chains of old (CTYACCT1) read and write as they did, byte for
    // byte; a checkpoint moves one to CTYACCT2, which a box holding the old
    // takes
    #[test]
    fn old_chains_keep_their_bytes_and_move_on_with_a_checkpoint() {
        let root = Keys::from_master([9; 32]);
        let g0 = root.gen0();
        let (laptop, lm) = dev(1);
        let (_, pm) = dev(2);
        let mut a = Account::new(root.owner());
        a.append(root.signer(), 0, root.recovery_public(), vec![lm.clone()], &g0, None, &[]).unwrap();
        a.append(&laptop, 0, root.recovery_public(), vec![lm.clone(), pm.clone()], &g0, None, &[pm.seal]).unwrap();
        let old = a.encode();
        assert_eq!(&old[..8], b"CTYACCT1");
        assert_eq!(Account::decode(&old).unwrap().encode(), old);
        // the old layout, field by field: magic, owner, count, each link
        let mut w = Writer::default();
        w.raw(b"CTYACCT1");
        w.raw(&root.owner());
        w.u64(2);
        for l in &a.links {
            w.bytes(&link_bytes(l));
        }
        assert_eq!(w.buf, old);
        let mut ring = Ring::default();
        ring.gens.insert(0, g0);
        let mut b = a.clone();
        b.checkpoint(root.signer(), &ring).unwrap();
        let c = b.compacted();
        assert_eq!(&c.encode()[..8], b"CTYACCT2");
        assert_eq!((c.start, c.links.len(), c.len()), (2, 1, 3));
        let c2 = Account::decode(&c.encode()).unwrap();
        assert_eq!(c2, c);
        assert!(c2.valid() && c2.replaces(&a) && !a.replaces(&c2));
        assert!(c2.reaches(&a.head()) && b.is_head(&c2.head()));
        assert_eq!(c2.devices(), a.devices());
        assert_eq!(c2.vouched(), a.vouched());
    }

    // An attacker's own root, signing a checkpoint far past the owner's chain
    // that lists the owner's devices: refused by a device holding the chain,
    // by one holding nothing, and by a box, whatever its length, unless the
    // users log holds that root (which only the owner's hand-over moves)
    #[test]
    fn a_checkpoint_of_another_root_is_never_taken_for_its_length() {
        let root = Keys::from_master([3; 32]);
        let (laptop, lm) = dev(1);
        let mut a = Account::new(root.owner());
        a.append(root.signer(), 0, root.recovery_public(), vec![lm.clone()], &root.gen0(), None, &[]).unwrap();
        let mallory = Keys::from_master([66; 32]);
        let mut ring = Ring::default();
        ring.gens.insert(0, mallory.gen0());
        // mallory's chain for this owner: a checkpoint at a huge start
        let cp = Checkpoint {
            root: mallory.owner(),
            vouched: vec![lm.sign],
            roots: sorted(vec![mallory.owner(), root.owner()]),
            devices: vec![lm.sign],
            archive: vec![],
        };
        let seals = sorted(vec![lm.seal, mallory.recovery_public()])
            .iter()
            .map(|t| Sealed { to: *t, sealed: seal_to(t, &mallory.gen0().to_bytes()).unwrap() })
            .collect();
        let mut forged = Account { owner: root.owner(), start: 1 << 40, before: [1; 32], links: vec![] };
        let mut l = Link {
            gen: 0,
            recovery: mallory.recovery_public(),
            devices: vec![lm.clone()],
            seals,
            prev: vec![],
            signer: mallory.owner(),
            hand_over: None,
            checkpoint: Some(cp),
            protected: false,
            temporary: vec![],
            signature: [0; 64],
        };
        l.signature = KeySigner::sign(mallory.signer(), &forged.signed(0, &l));
        forged.links.push(l);
        assert!(forged.valid(), "it checks by itself: what it is anchored to decides");
        assert!(!forged.replaces(&a) && !forged.replaces_anchored(&a, Some(&root.owner())));
        assert!(!newer(&a, &forged) && !newer(&Account::new(root.owner()), &forged));
        assert!(!newer_anchored(&Account::new(root.owner()), &forged, Some(&root.owner())));
        // the owner's own checkpoint far on is taken: its root is the root held
        let mut own = a.clone();
        own.checkpoint(root.signer(), &{
            let mut r = Ring::default();
            r.gens.insert(0, root.gen0());
            r
        })
        .unwrap();
        let own = own.compacted();
        assert!(own.replaces(&a) && newer(&a, &own));
        let _ = laptop;
    }

    // The security review's crafted chain: a link that keeps the generation
    // but carries a previous-generation seal. It is not a valid chain, and
    // walking the generations of it ends.
    #[test]
    fn a_link_that_keeps_the_generation_cannot_seal_the_one_before() {
        let root = Keys::generate().unwrap();
        let g0 = root.gen0();
        let rec = root.recovery_public();
        let (_, lm) = dev(1);
        let mut a = Account::new(root.owner());
        a.append(root.signer(), 0, rec, vec![lm.clone()], &g0, None, &[])
            .unwrap();
        a.append(root.signer(), 0, rec, vec![lm.clone()], &g0, None, &[])
            .unwrap();
        assert!(a.valid());
        // the second link given a seal of "the generation before" under its own
        let mut crafted = a.clone();
        crafted.links[1].prev =
            crypto::seal(&g0.wrap(), &prev_aad(&a.owner, 0), &g0.to_bytes()).unwrap();
        crafted.links[1].seals = vec![Sealed {
            to: rec,
            sealed: seal_to(&rec, &g0.to_bytes()).unwrap(),
        }];
        let crafted = crafted.resigned_from(1, root.signer());
        assert!(!crafted.valid());
        let ring = crafted.ring(&rec, &|b| root.unseal(b));
        assert_eq!(ring.gens.keys().copied().collect::<Vec<_>>(), vec![0]);
    }
}
