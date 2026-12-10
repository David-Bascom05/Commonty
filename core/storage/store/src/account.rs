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
    pub signature: [u8; 64],
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Account {
    pub owner: Key,
    pub links: Vec<Link>,
}

const MAGIC: &[u8; 8] = b"CTYACCT1";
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
    + MOST_SEALS * (32 + 8 + MOST_SEALED) + 8 + MOST_PREV + 32 + 256;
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
            links: vec![],
        }
    }

    // what link `i` signs: the owner, its place, the link before (by hash) and itself
    fn signed(&self, i: usize, l: &Link) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(b"commonty account link v1");
        w.raw(&self.owner);
        w.u64(i as u64);
        let before = match i.checked_sub(1).and_then(|j| self.links.get(j)) {
            Some(p) => *blake3::hash(&link_bytes(p)).as_bytes(),
            None => [0; 32],
        };
        w.raw(&before);
        put_link_body(&mut w, l);
        w.buf
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(MAGIC);
        w.raw(&self.owner);
        w.u64(self.links.len() as u64);
        for l in &self.links {
            w.bytes(&link_bytes(l));
        }
        w.buf
    }

    pub fn decode(b: &[u8]) -> Result<Account, Error> {
        let mut r = Reader::new(b);
        if r.raw(8)? != MAGIC {
            return Err(Error::Corrupt("not an account"));
        }
        let owner = r.hash()?;
        let n = r.count(8)?;
        // a bound on what a box checks for anyone who offers a chain
        if n > MOST_LINKS {
            return Err(Error::Corrupt("account too long"));
        }
        let mut links = Vec::with_capacity(n);
        for _ in 0..n {
            links.push(get_link(r.bytes()?)?);
        }
        if !r.done() {
            return Err(Error::Corrupt("account"));
        }
        if links.iter().filter(|l| l.hand_over.is_some()).count() > MOST_HAND_OVERS {
            return Err(Error::Corrupt("account: too many hand-overs"));
        }
        Ok(Account { owner, links })
    }

    fn core_links(&self) -> Vec<CoreLink> {
        self.links
            .iter()
            .map(|l| CoreLink {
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
            })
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
        }) && chain_ok(&self.owner, &self.core_links())
            && self.room_ok()
    }

    // device links since the root last signed one: at DEVICE_RUN, a device
    // signs no more until the recovery key does
    pub fn device_run(&self) -> usize {
        let mut root = self.owner;
        let mut run = 0;
        for (i, l) in self.links.iter().enumerate() {
            if i > 0 {
                run = if l.signer == root { 0 } else { run + 1 };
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
        let mut root = self.owner;
        let mut run = 0;
        let keys = |ds: &[Member]| {
            let mut k = ds.iter().map(|d| (d.sign, d.seal)).collect::<Vec<_>>();
            k.sort();
            k
        };
        for (i, l) in self.links.iter().enumerate() {
            if i > 0 {
                if l.signer == root {
                    run = 0;
                } else {
                    let prev = &self.links[i - 1];
                    run += 1;
                    // below the root's headroom, changing something, and at
                    // most DEVICE_RUN in a row before the root signs again
                    if i >= MOST_LINKS - HEADROOM
                        || run > DEVICE_RUN
                        || (l.gen == prev.gen && keys(&l.devices) == keys(&prev.devices))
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

    // the root in force for link `i`: after the links before it
    pub fn root_at(&self, i: usize) -> Key {
        root_at(&self.owner, &self.core_links(), i)
    }

    // the devices a vouched device brought in (core::account::vouched)
    pub fn vouched(&self) -> Vec<Key> {
        vouched(&self.owner, &self.core_links(), self.links.len())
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
        // where the chains part (this one may extend `held`, or fork off it:
        // a chain the old root signed again from an earlier link)
        let common = self.common(held);
        if self.links.len() <= common {
            return false;
        }
        let v0 = vouched(&self.owner, &held.core_links(), common);
        if backed_from(&self.core_links(), common, &v0) {
            return false;
        }
        let left = self.vouched();
        let all_gone = !v0.iter().any(|k| left.contains(k));
        let me_gone = self.member(me).is_none();
        let full = self.links.len() > MOST_LINKS - HEADROOM;
        all_gone || me_gone || full
    }

    // links up to and including the last hand-over
    pub fn pinned(&self) -> usize {
        pinned(&self.core_links())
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

    pub fn member(&self, sign: &Key) -> Option<&Member> {
        self.devices().iter().find(|d| d.sign == *sign)
    }

    // whether this chain is `other` with links added (or the same)
    pub fn extends(&self, other: &Account) -> bool {
        self.owner == other.owner
            && self.links.len() >= other.links.len()
            && self.links.iter().zip(&other.links).all(|(a, b)| same_link(a, b))
    }

    // how many links this chain shares with `other` from the start: a link is
    // what its signer signed, so a copy signed again (another signature over
    // the same link) is the same link and never a fork
    pub fn common(&self, other: &Account) -> usize {
        self.links
            .iter()
            .zip(&other.links)
            .take_while(|(a, b)| same_link(a, b))
            .count()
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
        let common = self.common(held);
        let by_root = self
            .links
            .get(common)
            .is_some_and(|l| l.signer == self.root_at(common));
        // two hand-overs racing from one old root (core::account::race_wins)
        let race = race_wins(&self.owner, &held.core_links(), &self.core_links(), common);
        self.owner == held.owner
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
        w.u64(self.links.len() as u64);
        w.raw(&self.links.last().map_or([0; 32], link_id));
        w.buf
    }

    // whether a head names this chain's newest link
    pub fn is_head(&self, head: &[u8]) -> bool {
        self.reaches(head) && head_len(head) == Some(self.links.len())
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
            Some(i) => self.links.get(i).is_some_and(|l| {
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
        let mut link = Link {
            gen,
            recovery,
            devices,
            seals,
            prev,
            signer: signer.public(),
            hand_over: None,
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
        let mut link = Link {
            gen,
            recovery: new_recovery,
            devices,
            seals,
            prev,
            signer: old.public(),
            hand_over: Some(HandOver {
                root: new.public(),
                witness: witness.public(),
                proof: [0; 64],
                witnessed: [0; 64],
            }),
            signature: [0; 64],
        };
        let msg = self.signed(self.links.len(), &link);
        link.signature = old.sign(&msg);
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

fn get_link(b: &[u8]) -> Result<Link, Error> {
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
    // witness, their signatures and the signature
    let hand_over = match r.left() {
        64 => None,
        256 => {
            let root = r.hash()?;
            let witness = r.hash()?;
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
        _ => return Err(Error::Corrupt("account link")),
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
        signature,
    })
}

// whether a device takes a chain a box holds over its own: by the boxes' rule,
// and only when it differs
// the owner is this device's own (from init, the recovery key or the join
// answer), never one a box names: a chain of another owner, however valid,
// is never taken (valid() checks the first link is that owner's root)
pub fn newer(mine: &Account, theirs: &Account) -> bool {
    theirs.owner == mine.owner
        && theirs != mine
        && (mine.links.is_empty() && theirs.valid() || theirs.replaces(mine))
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
            signature: [8; 64],
        };
        let b = link_bytes(&l);
        assert_eq!(b.len(), MOST_LINK_BYTES);
        assert_eq!(MOST_LINK_BYTES, 22728, "the storage Worker's bound, too");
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
