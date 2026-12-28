//! A TV's shelf (docs/design/tv.md, The shelf): files on the person's boxes
//! that one TV reads, sealed under a key of that shelf alone. The key goes to
//! the TV in the letter that lets it in; the person's own devices keep it to
//! write the shelf. It opens nothing else of theirs.
//!
//! An item (a picture, a subtitle, a video's chunk keys) is named by a keyed
//! hash of what it holds, so one never changes and none can stand in another's
//! place. The list names the items, and is the one file written over: it
//! carries a number, and a TV takes none lower than it has seen.
use crate::codec::{Reader, Writer};
use crate::crypto::{open, padded_len, random_bytes, seal, OVERHEAD};
use crate::keys::Key;
use crate::shared::SharedFile;
use crate::Error;
use commonty_storage_core::order::Hash;
use std::collections::BTreeSet;
use zeroize::Zeroizing;

/// The list's name on the shelf. No item has it: theirs are 64 hex digits.
pub const LIST: &str = "list";
/// What a TV leaves, sealed like a file of its shelf: no item has this name.
const NOTE: &str = "note";
/// The most one file of a shelf holds, sealed.
pub const MOST: usize = 64 << 20;

const NAMES: &str = "commonty storage 2026-12 tv shelf names";
const SEALS: &str = "commonty storage 2026-12 tv shelf seals";

/// Wiped when dropped, and never printed.
#[derive(Clone)]
pub struct ShelfKey {
    whole: Zeroizing<Key>,
    names: Zeroizing<Key>,
    seals: Zeroizing<Key>,
}

/// A file to put on the shelf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub bytes: Vec<u8>,
}

impl ShelfKey {
    pub fn random() -> Result<ShelfKey, Error> {
        random_bytes().map(ShelfKey::from_bytes)
    }

    pub fn from_bytes(whole: Key) -> ShelfKey {
        ShelfKey {
            names: Zeroizing::new(blake3::derive_key(NAMES, &whole)),
            seals: Zeroizing::new(blake3::derive_key(SEALS, &whole)),
            whole: Zeroizing::new(whole),
        }
    }

    /// For the letter, and to keep.
    pub fn to_bytes(&self) -> Zeroizing<Key> {
        self.whole.clone()
    }

    /// The name of an item that holds `plain`.
    pub fn name(&self, plain: &[u8]) -> String {
        blake3::keyed_hash(&self.names, plain).to_hex().to_string()
    }

    pub fn item(&self, plain: &[u8]) -> Result<Item, Error> {
        let name = self.name(plain);
        Ok(Item { bytes: self.seal(&name, plain)?, name })
    }

    /// What an item holds: only what it is named for.
    pub fn open_item(&self, name: &str, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        let plain = self.open(name, bytes)?;
        let named = blake3::Hash::from_hex(name).map_err(|_| Error::Tampered("not an item of a shelf"))?;
        // compared as BLAKE3 outputs: Hash's == is constant-time
        if blake3::keyed_hash(&self.names, &plain) != named {
            return Err(Error::Tampered("another item in this one's place"));
        }
        Ok(plain)
    }

    /// The list, one number higher with every change.
    pub fn seal_list(&self, number: u64, plain: &[u8]) -> Result<Vec<u8>, Error> {
        let mut w = Writer::default();
        w.u64(number);
        w.raw(plain);
        self.seal(LIST, &w.buf)
    }

    /// The list and its number. `seen`: the highest number met before.
    pub fn open_list(&self, bytes: &[u8], seen: u64) -> Result<(u64, Vec<u8>), Error> {
        let plain = self.open(LIST, bytes)?;
        let mut r = Reader::new(&plain);
        let number = r.u64()?;
        if number < seen {
            return Err(Error::Tampered("an older list than one seen before"));
        }
        Ok((number, r.rest().to_vec()))
    }

    /// What a TV leaves for the person's devices.
    pub fn seal_note(&self, plain: &[u8]) -> Result<Vec<u8>, Error> {
        self.seal(NOTE, plain)
    }

    pub fn open_note(&self, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        self.open(NOTE, bytes)
    }

    // padded, so a box learns only the top bits of a size
    fn seal(&self, name: &str, plain: &[u8]) -> Result<Vec<u8>, Error> {
        let len = u32::try_from(plain.len()).ok().filter(|_| padded_len(plain.len()) + OVERHEAD <= MOST);
        let len = len.ok_or_else(|| Error::Refused("too large for a TV's shelf".into()))?;
        let mut padded = Vec::with_capacity(padded_len(plain.len()));
        padded.extend_from_slice(&len.to_be_bytes());
        padded.extend_from_slice(plain);
        padded.resize(padded_len(plain.len()), 0);
        seal(&self.seals, name.as_bytes(), &padded)
    }

    fn open(&self, name: &str, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        if bytes.len() > MOST {
            return Err(Error::Tampered("too large for a TV's shelf"));
        }
        let padded = open(&self.seals, name.as_bytes(), bytes)?;
        let (len, rest) = padded.split_first_chunk::<4>().ok_or(Error::Corrupt("a shelf's file"))?;
        let plain = rest.get(..u32::from_be_bytes(*len) as usize).ok_or(Error::Corrupt("a shelf's file"))?;
        Ok(plain.to_vec())
    }
}

/// The stored objects a video is in: what the TV's pass must name.
pub fn objects(f: &SharedFile) -> BTreeSet<Hash> {
    crate::shared::bundles(&f.chunks)
}
