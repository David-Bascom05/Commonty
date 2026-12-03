use crate::codec::{Reader, Writer};
use crate::crypto;
use crate::keys::{seal_to, verify, GenKeys, Key, KeySigner, Ring, Signers};
use crate::Error;
use commonty_storage_core::account::{chain_ok, Link as CoreLink};

// The owner's account on the boxes (`account`): a chain of signed links, each
// naming the devices after it and the owner key generation they share
// (docs/design/storage.md, Keys). Anyone holding only the owner's root key
// can check it: the first link is the root's, every later one signed by the
// root or a device of the link before (core::account::chain_ok). Boxes and
// the Worker take a device's records and requests only while the newest
// link lists it, and take a new chain only when it extends the one they hold.
pub const ACCOUNT: &str = "account";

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub gen: u64,
    // the recovery key's X25519 half, the same in every link
    pub recovery: Key,
    pub devices: Vec<Member>,
    // this link's generation, sealed to devices that get it here: all of them
    // and the recovery key when the generation moves, a new device otherwise
    pub seals: Vec<Sealed>,
    // the generation before, sealed under this one's, when the generation moves
    pub prev: Vec<u8>,
    pub signer: Key,
    pub signature: [u8; 64],
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Account {
    pub owner: Key,
    pub links: Vec<Link>,
}

const MAGIC: &[u8; 8] = b"CTYACCT1";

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
        let mut links = Vec::with_capacity(n);
        for _ in 0..n {
            links.push(get_link(r.bytes()?)?);
        }
        if !r.done() {
            return Err(Error::Corrupt("account"));
        }
        Ok(Account { owner, links })
    }

    // every signature good, the chain the owner's by the core's rule, and
    // the recovery half never changed
    pub fn valid(&self) -> bool {
        let core: Vec<CoreLink> = self
            .links
            .iter()
            .map(|l| CoreLink {
                signer: l.signer,
                gen: l.gen,
                devices: l.devices.iter().map(|d| d.sign).collect(),
            })
            .collect();
        chain_ok(&self.owner, &core)
            && self.links.iter().enumerate().all(|(i, l)| {
                l.recovery == self.links[0].recovery
                    && verify(&l.signer, &self.signed(i, l), &l.signature)
            })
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
            && self.links.iter().zip(&other.links).all(|(a, b)| a == b)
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
            signature: [0; 64],
        };
        link.signature = signer.sign(&self.signed(self.links.len(), &link));
        self.links.push(link);
        if !self.valid() {
            self.links.pop();
            return Err(Error::Refused(
                "that change is not one this signer may make".into(),
            ));
        }
        Ok(())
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
            // the link that moved to generation g carries the one before
            let Some(l) = self.links.iter().find(|l| l.gen == g && !l.prev.is_empty()) else {
                break;
            };
            let Some(before) = g.checked_sub(1) else {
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

fn link_bytes(l: &Link) -> Vec<u8> {
    let mut w = Writer::default();
    put_link_body(&mut w, l);
    w.raw(&l.signature);
    w.buf
}

fn get_link(b: &[u8]) -> Result<Link, Error> {
    let mut r = Reader::new(b);
    let gen = r.u64()?;
    let recovery = r.hash()?;
    let n = r.count(80)?;
    let mut devices = Vec::with_capacity(n);
    for _ in 0..n {
        devices.push(Member {
            id: r.u64()?,
            name: r.string()?,
            sign: r.hash()?,
            seal: r.hash()?,
        });
    }
    let n = r.count(40)?;
    let mut seals = Vec::with_capacity(n);
    for _ in 0..n {
        seals.push(Sealed {
            to: r.hash()?,
            sealed: r.bytes()?.to_vec(),
        });
    }
    let prev = r.bytes()?.to_vec();
    let signer = r.hash()?;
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
        signature,
    })
}

// the longer of two valid chains when one extends the other; `mine` otherwise
pub fn newer(mine: &Account, theirs: &Account) -> bool {
    theirs.valid() && theirs.extends(mine) && theirs.links.len() > mine.links.len()
}
