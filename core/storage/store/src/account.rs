use crate::codec::{Reader, Writer};
use crate::crypto;
use crate::keys::{seal_to, verify, GenKeys, Key, KeySigner, Ring, Signers};
use crate::Error;
use commonty_storage_core::account::{chain_ok, may_replace, Link as CoreLink};

// The owner's account on the boxes (`account`): a chain of signed links, each
// naming the devices after it and the owner key generation they share
// (docs/design/storage.md, Keys). Anyone holding only the owner's root key
// can check it: the first link is the root's, every later one signed by the
// root or a device of the link before (core::account::chain_ok). Boxes and
// the Worker take a device's records and requests only while the newest
// link lists it, and take a new chain only when it extends the one they hold.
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
                sealed_prev: !l.prev.is_empty(),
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

    // how many links this chain shares with `other` from the start
    pub fn common(&self, other: &Account) -> usize {
        self.links
            .iter()
            .zip(&other.links)
            .take_while(|(a, b)| a == b)
            .count()
    }

    // Whether a holder of `held` takes this chain instead (core::account::
    // may_replace): it must be the same owner's and valid, and extend `held`
    // or be a longer branch the root signed off it.
    pub fn replaces(&self, held: &Account) -> bool {
        let common = self.common(held);
        let by_root = self
            .links
            .get(common)
            .is_some_and(|l| l.signer == self.owner);
        self.owner == held.owner
            && self.valid()
            && may_replace(
                held.links.len() as u64,
                self.links.len() as u64,
                common as u64,
                by_root,
            )
    }

    // the newest link, as a box remembers it apart from the chain: how many
    // links, and the last one's hash
    pub fn head(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u64(self.links.len() as u64);
        w.raw(
            &self
                .links
                .last()
                .map_or([0; 32], |l| *blake3::hash(&link_bytes(l)).as_bytes()),
        );
        w.buf
    }

    // whether this chain has the link a head names (it extends that chain)
    pub fn reaches(&self, head: &[u8]) -> bool {
        let mut r = Reader::new(head);
        let (Ok(n), Ok(h)) = (r.u64(), r.hash()) else {
            return false;
        };
        match (n as usize).checked_sub(1) {
            None => true,
            Some(i) => self
                .links
                .get(i)
                .is_some_and(|l| *blake3::hash(&link_bytes(l)).as_bytes() == h),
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

    // The same chain with every link from `from` on signed by the root
    // instead: what they say (devices, generations, seals) unchanged, so no key
    // changes; boxes take it over any branch that leaves this chain at or
    // after `from` once it is longer (core::account::may_replace).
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
