//! A contact's space for one app: pages of up to 500 things, a root that
//! names the pages, and the door, the root's own place sealed under the
//! space's key. Pages and the root are ordinary files of the person's own.
//!
//! What may be read is one list of bundles for each page, and an `Order` the
//! person's device signs that names the lists in force by their hash. The
//! boxes keep both and read nothing else for a contact. There is no older key
//! in here: a new key opens the newest root and nothing before it.
use crate::decide::Admitted;
use crate::Key;
use commonty_storage::client::SharedChunk;
use commonty_storage::codec::{Reader, Writer};
use commonty_storage::keys::Signers;
use commonty_storage::shared::{self, SharedFile};
use commonty_storage::stripe::Stripe;
use commonty_storage::crypto;
use ed25519_dalek::{Signature, VerifyingKey};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const PAGE: usize = 500;
/// 1,000,000 things an app
pub const MOST_PAGES: usize = 2000;
const MOST_DEVICES: usize = 256;

const PAGE_MAGIC: &[u8] = b"commonty contact page v1";
const ROOT_MAGIC: &[u8] = b"commonty contact root v1";
const ORDER_MAGIC: &[u8] = b"commonty-accounts-contact-order/v1\0";
const LIST: &str = "commonty 2027-01-01 recovery contact list v1";
const MARK: &str = "commonty 2027-01-01 recovery contact thing v1";

/// A thing as the contact's app reads it from a page.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub facts: Vec<u8>,
    pub files: Vec<(String, SharedFile)>,
}

fn bad(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Which things lie on which page: each stays where it was, those gone leave
/// room that new ones take, so taking one out changes one page.
pub fn arrange(before: &[Vec<String>], now: &BTreeMap<String, Admitted>) -> Vec<Vec<String>> {
    let mut placed: BTreeSet<&str> = BTreeSet::new();
    let mut pages: Vec<Vec<String>> = Vec::new();
    for p in before {
        let kept: Vec<String> = p.iter().filter(|n| now.contains_key(*n) && placed.insert(n)).take(PAGE).cloned().collect();
        pages.push(kept);
    }
    let mut new = now.keys().filter(|n| !placed.contains(n.as_str())).cloned();
    for p in pages.iter_mut() {
        while p.len() < PAGE {
            match new.next() {
                Some(n) => p.push(n),
                None => break,
            }
        }
    }
    let rest: Vec<String> = new.collect();
    pages.extend(rest.chunks(PAGE).map(<[String]>::to_vec));
    pages.retain(|p| !p.is_empty());
    pages
}

/// A page's bytes, of things the one function let in.
pub fn page(things: &[&Admitted]) -> Result<Vec<u8>, String> {
    if things.is_empty() || things.len() > PAGE {
        return Err(format!("{} things on a page", things.len()));
    }
    let signers = things.iter().flat_map(|t| t.files()).map(|f| &f.1.signers).next().cloned().unwrap_or_default();
    let mut w = Writer::default();
    w.raw(PAGE_MAGIC);
    write_signers(&mut w, &signers);
    // each stripe's record once, however many chunks lie in it
    let (mut stripes, mut at): (Vec<Vec<u8>>, HashMap<Vec<u8>, u32>) = Default::default();
    for (_, f) in things.iter().flat_map(|t| t.files()) {
        if f.signers.owner != signers.owner {
            return Err("two people's files on one page".into());
        }
        for c in &f.chunks {
            let s = c.stripe.encode();
            at.entry(s.clone()).or_insert_with(|| {
                stripes.push(s);
                stripes.len() as u32 - 1
            });
        }
    }
    w.u64(stripes.len() as u64);
    for s in &stripes {
        w.bytes(s);
    }
    w.u64(things.len() as u64);
    for t in things {
        w.str(t.name());
        w.bytes(t.facts());
        w.u64(t.files().len() as u64);
        for (role, f) in t.files() {
            w.str(role);
            w.u64(f.chunks.len() as u64);
            for c in &f.chunks {
                w.raw(&c.id);
                w.u64(c.len);
                w.raw(&c.key);
                w.raw(&c.hash);
                w.u64(c.offset);
                w.u32(c.sealed);
                w.u32(at[&c.stripe.encode()]);
            }
        }
    }
    Ok(w.buf)
}

/// What a page holds, on the contact's device. It comes from boxes, so every
/// size and number is checked.
pub fn read_page(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let mut r = Reader::new(bytes);
    if r.raw(PAGE_MAGIC.len()).map_err(bad)? != PAGE_MAGIC {
        return Err("not a page".into());
    }
    let signers = read_signers(&mut r)?;
    let n = r.count(4).map_err(bad)?;
    let mut stripes = Vec::with_capacity(n);
    for _ in 0..n {
        let s = Stripe::decode(r.bytes().map_err(bad)?).map_err(bad)?;
        shared::check_stripe(&s).map_err(bad)?;
        stripes.push(s);
    }
    let n = r.count(16).map_err(bad)?;
    if n > PAGE {
        return Err("too many things on a page".into());
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let name = r.string().map_err(bad)?;
        let facts = r.bytes().map_err(bad)?.to_vec();
        let mut files = Vec::new();
        for _ in 0..r.count(12).map_err(bad)? {
            let role = r.string().map_err(bad)?;
            let many = r.count(120).map_err(bad)?;
            let mut chunks = Vec::with_capacity(many);
            for _ in 0..many {
                let (id, len) = (r.hash().map_err(bad)?, r.u64().map_err(bad)?);
                let (key, hash) = (r.hash().map_err(bad)?, r.hash().map_err(bad)?);
                let (offset, sealed) = (r.u64().map_err(bad)?, r.u32().map_err(bad)?);
                let stripe = stripes.get(r.u32().map_err(bad)? as usize).ok_or("a chunk in no stripe")?.clone();
                let c = SharedChunk { id, len, key, hash, offset, sealed, stripe };
                shared::check_chunk(&c).map_err(bad)?;
                chunks.push(c);
            }
            files.push((role, SharedFile { signers: signers.clone(), chunks }));
        }
        out.push(Entry { name, facts, files });
    }
    if !r.done() {
        return Err("bytes after a page".into());
    }
    Ok(out)
}

fn write_signers(w: &mut Writer, s: &Signers) {
    w.raw(&s.owner);
    w.bool(s.root.is_some());
    if let Some(r) = &s.root {
        w.raw(r);
    }
    w.u64(s.devices.len() as u64);
    for d in &s.devices {
        w.raw(d);
    }
}

fn read_signers(r: &mut Reader) -> Result<Signers, String> {
    let owner = r.hash().map_err(bad)?;
    let root = if r.bool().map_err(bad)? { Some(r.hash().map_err(bad)?) } else { None };
    let n = r.count(32).map_err(bad)?;
    if n > MOST_DEVICES {
        return Err("too many devices".into());
    }
    let devices = (0..n).map(|_| r.hash().map_err(bad)).collect::<Result<_, _>>()?;
    Ok(Signers { owner, root, devices, left: Default::default() })
}

/// The root's bytes: where each page lies.
pub fn root(pages: &[SharedFile]) -> Result<Vec<u8>, String> {
    if pages.len() > MOST_PAGES {
        return Err("too many things for one space".into());
    }
    let mut w = Writer::default();
    w.raw(ROOT_MAGIC);
    w.u64(pages.len() as u64);
    for p in pages {
        w.bytes(&shared::encode(p));
    }
    Ok(w.buf)
}

pub fn read_root(bytes: &[u8]) -> Result<Vec<SharedFile>, String> {
    let mut r = Reader::new(bytes);
    if r.raw(ROOT_MAGIC.len()).map_err(bad)? != ROOT_MAGIC {
        return Err("not a root".into());
    }
    let n = r.count(4).map_err(bad)?;
    if n > MOST_PAGES {
        return Err("too many pages".into());
    }
    let out = (0..n).map(|_| shared::decode(r.bytes().map_err(bad)?).map_err(bad)).collect::<Result<_, _>>()?;
    if !r.done() {
        return Err("bytes after a root".into());
    }
    Ok(out)
}

/// Which space a door or an order is of: whose, which naming, which app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Of {
    pub fleet: Key,
    pub account: Key,
    pub naming: u64,
    pub app: String,
}

fn door_aad(of: &Of, number: u64) -> Vec<u8> {
    let mut w = Writer::default();
    w.str("commonty contact door v1");
    write_of(&mut w, of);
    w.u64(number);
    w.buf
}

fn write_of(w: &mut Writer, of: &Of) {
    w.raw(&of.fleet);
    w.raw(&of.account);
    w.u64(of.naming);
    w.str(&of.app);
}

/// The root's place, sealed under the space's key: all that the key opens.
pub fn door(key: &Key, of: &Of, number: u64, root: &SharedFile) -> Result<Vec<u8>, String> {
    crypto::seal(key, &door_aad(of, number), &shared::encode(root)).map_err(bad)
}

pub fn open_door(key: &Key, of: &Of, number: u64, door: &[u8]) -> Result<SharedFile, String> {
    let plain = crypto::open(key, &door_aad(of, number), door).map_err(|_| "this key does not open it")?;
    shared::decode(&plain).map_err(bad)
}

/// The bundles some files lie in, as the boxes keep them: sorted, each once.
pub fn list<'a>(files: impl Iterator<Item = &'a SharedFile>) -> Vec<u8> {
    let all: BTreeSet<Key> = files.flat_map(|f| shared::bundles(&f.chunks)).collect();
    all.into_iter().flatten().collect()
}

pub fn list_hash(list: &[u8]) -> Key {
    blake3::derive_key(LIST, list)
}

/// Whether a list's bytes are one: whole names, sorted, each once.
pub fn is_list(list: &[u8]) -> bool {
    list.len() % 32 == 0 && list.chunks_exact(32).zip(list.chunks_exact(32).skip(1)).all(|(a, b)| a < b)
}

pub fn lists(list: &[u8], bundle: &Key) -> bool {
    let (mut from, mut to) = (0, list.len() / 32);
    while from < to {
        let mid = (from + to) / 2;
        match list[mid * 32..mid * 32 + 32].cmp(bundle) {
            std::cmp::Ordering::Equal => return true,
            std::cmp::Ordering::Less => from = mid + 1,
            std::cmp::Ordering::Greater => to = mid,
        }
    }
    false
}

/// What a thing and its files are, in one value: the same only while nothing
/// of it changed.
pub fn mark(t: &Admitted) -> Key {
    let mut w = Writer::default();
    w.str(t.name());
    w.bytes(t.facts());
    for (role, f) in t.files() {
        w.str(role);
        w.u64(f.chunks.len() as u64);
        for c in &f.chunks {
            w.raw(&c.id);
            w.raw(&c.key);
        }
    }
    blake3::derive_key(MARK, &w.buf)
}

/// Whether the key must change to go from what was in to what is: anything
/// that left, or is no longer what it was. Adding changes no key.
pub fn needs_new_key(before: &BTreeMap<String, Key>, now: &BTreeMap<String, Key>) -> bool {
    before.iter().any(|(n, m)| now.get(n) != Some(m))
}

/// What the person's device signs for the boxes: the space as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub of: Of,
    /// rises by each order: a box never takes a lower one
    pub number: u64,
    /// the number of the order whose key is in force: shares are of it
    pub key: u64,
    pub boxes: u16,
    /// what shows of a share that it is of this key (split.rs)
    pub check: Vec<u8>,
    /// hashes of the contact's sealed part and of the door
    pub sealed: Key,
    pub door: Key,
    /// the lists of what may be read, by their hash
    pub lists: Vec<Key>,
    pub by: Key,
}

impl Order {
    pub fn bytes(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(ORDER_MAGIC);
        write_of(&mut w, &self.of);
        w.u64(self.number);
        w.u64(self.key);
        w.u32(self.boxes as u32);
        w.bytes(&self.check);
        w.raw(&self.sealed);
        w.raw(&self.door);
        w.u64(self.lists.len() as u64);
        for l in &self.lists {
            w.raw(l);
        }
        w.raw(&self.by);
        w.buf
    }

    pub fn read(bytes: &[u8]) -> Result<Order, String> {
        let mut r = Reader::new(bytes);
        if r.raw(ORDER_MAGIC.len()).map_err(bad)? != ORDER_MAGIC {
            return Err("not an order".into());
        }
        let (fleet, account) = (r.hash().map_err(bad)?, r.hash().map_err(bad)?);
        let (naming, app) = (r.u64().map_err(bad)?, r.string().map_err(bad)?);
        let (number, key) = (r.u64().map_err(bad)?, r.u64().map_err(bad)?);
        let boxes = u16::try_from(r.u32().map_err(bad)?).map_err(bad)?;
        let check = r.bytes().map_err(bad)?.to_vec();
        let (sealed, door) = (r.hash().map_err(bad)?, r.hash().map_err(bad)?);
        let n = r.count(32).map_err(bad)?;
        if n > MOST_PAGES + 1 || app.is_empty() || app.len() > 64 || boxes == 0 || boxes > crate::split::MOST_BOXES || key > number || check.len() > 32 * 256 {
            return Err("an order that cannot be".into());
        }
        let lists = (0..n).map(|_| r.hash().map_err(bad)).collect::<Result<_, _>>()?;
        let by = r.hash().map_err(bad)?;
        if !r.done() {
            return Err("bytes after an order".into());
        }
        Ok(Order { of: Of { fleet, account, naming, app }, number, key, boxes, check, sealed, door, lists, by })
    }

    /// Whether `by` signed it. Whether `by` may speak for the account is the
    /// users log's to say, and the caller's to ask.
    pub fn signed(&self, signature: &[u8; 64]) -> bool {
        VerifyingKey::from_bytes(&self.by).is_ok_and(|k| k.verify_strict(&self.bytes(), &Signature::from_bytes(signature)).is_ok())
    }
}

/// What an order names of something kept beside it.
pub fn hash(bytes: &[u8]) -> Key {
    *blake3::hash(bytes).as_bytes()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::decide::tests::{on, Made, Own, ANN};
    use crate::decide::{decide, Answer};
    use commonty_storage_core::durable::Holder;
    use ed25519_dalek::{Signer, SigningKey};

    // a made-up file of `owner`: `chunks` chunks in one bundle
    pub(crate) fn file(owner: Key, seed: &[u8], chunks: usize) -> SharedFile {
        let h = |t: &str, i: usize| *blake3::keyed_hash(blake3::hash(seed).as_bytes(), format!("{t}{i}").as_bytes()).as_bytes();
        let len = 4u64 << 20;
        let stripe = Stripe {
            bundle: h("bundle", 0),
            k: 2,
            m: 1,
            piece_len: commonty_storage_core::ratio::piece_len(len, 2).unwrap(),
            len,
            fingerprints: (0..3).map(|i| h("print", i)).collect(),
            roots: (0..3).map(|i| h("root", i)).collect(),
            signer: owner,
            signature: [7; 64],
            rev: 1,
            holders: (0..3).map(|i| Holder { piece: i, place: i, gen: 1 }).collect(),
        };
        let chunks = (0..chunks)
            .map(|i| SharedChunk { id: h("id", i), len: 1000, key: h("key", i), hash: h("hash", i), offset: i as u64 * 2000, sealed: 1000, stripe: stripe.clone() })
            .collect();
        SharedFile { signers: Signers { owner, root: Some(owner), devices: vec![[4; 32]], left: Default::default() }, chunks }
    }

    fn library(names: impl Iterator<Item = usize>) -> BTreeMap<String, Admitted> {
        let app = names.fold(Made::default(), |a, i| a.with(&format!("p{i:05}"), Some(Answer::In), &[&format!("Photos/{i}")]));
        decide(&on(), &ANN, &app, &mut Own).unwrap().inside
    }

    fn of() -> Of {
        Of { fleet: [9; 32], account: [2; 32], naming: 1, app: "photos".into() }
    }

    #[test]
    fn a_page_reads_back_as_it_was_written() {
        let lib = library(0..40);
        let bytes = page(&lib.values().collect::<Vec<_>>()).unwrap();
        let back = read_page(&bytes).unwrap();
        assert_eq!(back.len(), 40);
        for (e, t) in back.iter().zip(lib.values()) {
            assert_eq!((e.name.as_str(), e.facts.as_slice()), (t.name(), t.facts()));
            assert_eq!(shared::encode(&e.files[0].1), shared::encode(&t.files()[0].1));
        }
        // no cut or changed page makes a reader panic
        for i in (0..bytes.len()).step_by(37) {
            let _ = read_page(&bytes[..i]).unwrap_err();
            let mut b = bytes.clone();
            b[i] ^= 0xff;
            let _ = read_page(&b);
        }
    }

    #[test]
    fn taking_one_out_changes_one_page() {
        let before = arrange(&[], &library(0..1200));
        assert_eq!(before.iter().map(Vec::len).collect::<Vec<_>>(), vec![500, 500, 200]);
        let now = arrange(&before, &library((0..1200).filter(|i| *i != 700)));
        let changed: Vec<usize> = (0..3).filter(|i| before[*i] != now[*i]).collect();
        // the next page's place is filled only by something new
        assert_eq!((changed, now[1].len(), now[2].len()), (vec![1], 499, 200));
        let again = arrange(&now, &library((0..1201).filter(|i| *i != 700)));
        assert_eq!(again.iter().map(Vec::len).collect::<Vec<_>>(), vec![500, 500, 200]);
        assert!(!again.iter().flatten().any(|n| n == "p00700"));
        assert!(arrange(&before, &BTreeMap::new()).is_empty());
    }

    #[test]
    fn what_leaves_or_changes_asks_for_a_new_key_and_what_comes_does_not() {
        let marks = |l: &BTreeMap<String, Admitted>| l.iter().map(|(n, t)| (n.clone(), mark(t))).collect::<BTreeMap<_, _>>();
        let (two, three) = (marks(&library(0..2)), marks(&library(0..3)));
        assert!(!needs_new_key(&two, &three) && !needs_new_key(&two, &two));
        assert!(needs_new_key(&three, &two));
        let mut edited = two.clone();
        edited.insert("p00001".into(), [0; 32]);
        assert!(needs_new_key(&two, &edited));
    }

    #[test]
    fn the_door_opens_with_its_own_key_for_its_own_space_and_number() {
        let root = file(ANN, b"root", 1);
        let d = door(&[1; 32], &of(), 4, &root).unwrap();
        assert_eq!(shared::encode(&open_door(&[1; 32], &of(), 4, &d).unwrap()), shared::encode(&root));
        assert!(open_door(&[2; 32], &of(), 4, &d).is_err());
        assert!(open_door(&[1; 32], &of(), 5, &d).is_err());
        assert!(open_door(&[1; 32], &Of { app: "files".into(), ..of() }, 4, &d).is_err());
    }

    #[test]
    fn a_list_names_what_it_names_and_no_more() {
        let lib = library(0..20);
        let l = list(lib.values().flat_map(|t| t.files()).map(|f| &f.1));
        assert!(is_list(&l) && l.len() == 20 * 32);
        for t in lib.values() {
            assert!(lists(&l, &t.files()[0].1.chunks[0].stripe.bundle));
        }
        assert!(!lists(&l, &file(ANN, b"Photos/20", 1).chunks[0].stripe.bundle));
        let mut twice = l.clone();
        twice.extend_from_slice(&l[..32]);
        assert!(!is_list(&twice) && !is_list(&l[1..]));
    }

    #[test]
    fn an_order_counts_as_signed_and_for_nothing_else() {
        let device = SigningKey::from_bytes(&[5; 32]);
        let o = Order { of: of(), number: 3, key: 2, boxes: 3, check: vec![1; 64], sealed: [3; 32], door: [4; 32], lists: vec![[5; 32], [6; 32]], by: device.verifying_key().to_bytes() };
        let sig = device.sign(&o.bytes()).to_bytes();
        assert_eq!(Order::read(&o.bytes()).unwrap(), o);
        assert!(o.signed(&sig));
        for other in [
            Order { number: 4, ..o.clone() },
            Order { lists: vec![[5; 32]], ..o.clone() },
            Order { door: [0; 32], ..o.clone() },
            Order { of: Of { naming: 2, ..of() }, ..o.clone() },
            Order { by: SigningKey::from_bytes(&[6; 32]).verifying_key().to_bytes(), ..o.clone() },
        ] {
            assert!(!other.signed(&sig), "{other:?}");
        }
        assert!(Order::read(&Order { key: 4, ..o.clone() }.bytes()).is_err());
    }

    #[test]
    fn the_whole_way_and_after_a_change_the_old_key_opens_nothing_new() {
        use crate::parts;
        let bob = crypto_box::SecretKey::from_bytes([8; 32]);
        let first = parts::make(bob.public_key().as_bytes(), 3).unwrap();
        let second = parts::make(bob.public_key().as_bytes(), 3).unwrap();
        let root_file = root(&[file(ANN, b"page", 1)]).unwrap();
        assert_eq!(read_root(&root_file).unwrap().len(), 1);
        let d = door(&second.key, &of(), 2, &file(ANN, b"root", 1)).unwrap();
        let key = parts::open(&bob, &second.sealed, &second.worker, 3, &second.check, &second.shares[1..]).unwrap();
        assert!(open_door(&key, &of(), 2, &d).is_ok());
        assert!(open_door(&first.key, &of(), 2, &d).is_err());
    }
}
