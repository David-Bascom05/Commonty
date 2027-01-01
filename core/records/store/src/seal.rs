//! The core's [`Seal`] with the store's keys: sealed under the newest key
//! generation, signed by this device, under the name a box keeps it at. Names
//! are keyed hashes, so a box learns neither the store nor which device's log
//! is which.
use crate::envelope;
use commonty_records::codec::Writer;
use commonty_records::{LogId, Seal, ListKeys};
use commonty_storage::crypto;
use commonty_storage::keys::{KeySigner, Ring};
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

const LOCAL: &[u8] = b"commonty records journal v1";

#[derive(Clone)]
pub struct Keys {
    pub ring: Arc<Ring>,
    pub device: Arc<dyn KeySigner>,
    /// which store: `personal`, or a shared space's id
    pub store: String,
    /// the writer of each admitted log, from the access chain
    pub signers: Arc<RwLock<BTreeMap<LogId, [u8; 32]>>>,
}

impl Keys {
    pub fn new(ring: Arc<Ring>, device: Arc<dyn KeySigner>, store: &str) -> Keys {
        Keys { ring, device, store: store.to_string(), signers: Arc::default() }
    }

    /// The writers as the chain names them, and this device for its own logs
    /// until it does: the one in use, and one its changes are read from
    pub(crate) fn expect(&self, chain: &crate::chain::Chain, own: &[LogId]) {
        let mut signers = self.signers.write().unwrap_or_else(|e| e.into_inner());
        signers.clone_from(&chain.signers);
        for log in own {
            signers.entry(*log).or_insert_with(|| self.device.public());
        }
    }

    fn hidden(&self, what: &str, id: &[u8]) -> String {
        let mut w = Writer::default();
        w.bytes(self.store.as_bytes());
        w.bytes(what.as_bytes());
        w.raw(id);
        commonty_storage::stripe::hex(&blake3::keyed_hash(self.ring.naming(), &w.0).as_bytes()[..16])
    }

    /// The store's directory in the owner's space
    pub fn dir(&self) -> String {
        format!("{}/{}/", crate::DIR, self.hidden("store", &[]))
    }
    pub fn link_name(&self, number: u64) -> String {
        format!("{}access/{number:020}", self.dir())
    }
    pub fn log_dir(&self, log: &LogId) -> String {
        format!("{}l/{}/", self.dir(), self.hidden("log", log))
    }
    pub fn batch_name(&self, log: &LogId, n: u64) -> String {
        format!("{}{n:020}", self.log_dir(log))
    }

    /// A writer's copy of the settled checkpoint over `total` batches
    pub fn settled_name(&self, total: u64, log: &LogId) -> String {
        format!("{}settled/{total:020}-{}", self.dir(), self.hidden("settled", log))
    }

    /// One page of a checkpoint, by its hash
    pub fn page_dir(&self) -> String {
        format!("{}p/", self.dir())
    }
    pub fn page_name(&self, page: &commonty_records::Hash) -> String {
        format!("{}{}", self.page_dir(), self.hidden("page", page))
    }

    /// Whether `name`, on a box, is batch `n` of `log` as its writer signed it:
    /// told without the key it is sealed under
    pub(crate) fn signed(&self, log: &LogId, n: u64, name: &str, bytes: &[u8]) -> bool {
        let plain = self.batch_name(log, n);
        let writer = self.signers.read().unwrap_or_else(|e| e.into_inner()).get(log).copied();
        name == envelope::tagged(&plain, bytes) && envelope::read(&plain, bytes).is_some_and(|e| Some(e.signer) == writer)
    }

    /// What [`Seal::seal_local`] sealed, whichever generation it now says: a
    /// bad byte there is told from a key not held. `Err`: the key is lacking
    pub(crate) fn open_damaged(&self, sealed: &[u8]) -> Result<Option<Vec<u8>>, crate::store::Error> {
        let Some((generation, body)) = sealed.split_at_checked(8) else { return Ok(None) };
        if let Some(plain) = self.ring.gens.values().find_map(|keys| crypto::open(&keys.index, LOCAL, body).ok()) {
            return Ok(Some(plain));
        }
        let g = u64::from_le_bytes(generation.try_into().unwrap_or_default());
        // no account changes its keys so often: such a number is damage
        match self.has(g) || g > self.ring.current().0.saturating_add(1 << 20) {
            true => Ok(None),
            false => Err(crate::store::Error::Keys),
        }
    }

    /// Whether the key of generation `g` is held
    pub(crate) fn has(&self, g: u64) -> bool {
        self.ring.gen(g).is_ok()
    }

    /// Sealed and signed, to be kept as `name`
    pub fn seal_as(&self, name: &str, plain: &[u8]) -> Option<Vec<u8>> {
        let (generation, keys) = self.ring.current();
        let signer = self.device.public();
        let sealed = crypto::seal(&keys.data, &envelope::bound(name, generation, &signer), plain).ok()?;
        Some(envelope::write(name, generation, self.device.as_ref(), &sealed))
    }

    /// Who signed what was kept as `name`, where it is under keys that are yet
    /// to come
    pub fn sealed_ahead(&self, name: &str, bytes: &[u8]) -> Option<[u8; 32]> {
        let e = envelope::read(name, bytes)?;
        self.ring.gen(e.generation).is_err().then_some(e.signer)
    }

    /// What was kept as `name`, and who signed it
    pub fn open_as(&self, name: &str, bytes: &[u8]) -> Option<(Vec<u8>, [u8; 32])> {
        let e = envelope::read(name, bytes)?;
        let keys = self.ring.gen(e.generation).ok()?;
        let plain = crypto::open(&keys.data, &envelope::bound(name, e.generation, &e.signer), e.sealed).ok()?;
        Some((plain, e.signer))
    }
}

impl Seal for Keys {
    fn list_keys(&self) -> ListKeys {
        // from the naming key, which a change of keys keeps: a list cut or
        // sealed otherwise would not be the one another device builds
        let from = |what: &str| {
            let mut h = blake3::Hasher::new_derive_key(what);
            h.update(self.ring.naming()).update(self.store.as_bytes());
            *h.finalize().as_bytes()
        };
        ListKeys { seal: from("commonty records list seal 1"), cut: from("commonty records list cut 1") }
    }

    fn seal(&self, log: &LogId, n: u64, plain: &[u8]) -> Vec<u8> {
        // a failure (no randomness, no key) leaves bytes nothing will open
        self.seal_as(&self.batch_name(log, n), plain).unwrap_or_default()
    }

    fn open(&self, log: &LogId, n: u64, sealed: &[u8]) -> Option<Vec<u8>> {
        let (plain, signer) = self.open_as(&self.batch_name(log, n), sealed)?;
        let writer = *self.signers.read().unwrap_or_else(|e| e.into_inner()).get(log)?;
        (signer == writer).then_some(plain)
    }

    fn seal_local(&self, plain: &[u8]) -> Vec<u8> {
        let (generation, keys) = self.ring.current();
        let mut out = generation.to_le_bytes().to_vec();
        out.extend(crypto::seal(&keys.index, LOCAL, plain).unwrap_or_default());
        out
    }

    fn open_local(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        let (generation, sealed) = sealed.split_at_checked(8)?;
        let keys = self.ring.gen(u64::from_le_bytes(generation.try_into().ok()?)).ok()?;
        crypto::open(&keys.index, LOCAL, sealed).ok()
    }
}
