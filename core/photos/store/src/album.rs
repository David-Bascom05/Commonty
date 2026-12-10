//! A shared album (photos.md, Sharing): a shared-content namespace whose
//! entries point at their adder's own copy. Nothing is copied: an entry
//! carries the adder's chunk keys and hashes for the photo's original and
//! screen pictures (storage.md, Key hierarchy), sealed in the album under its
//! epoch key, and the adder grants the album's readers exactly the bundles
//! those chunks are in (shared-content.md, Who reads and writes, rule 8).
//! Taking a photo out, or a member out, or the adder losing Write, ends the
//! read at the boxes.
//!
//! In the album's space:
//!   e/<id>   one entry (Shared, JSON)
use crate::library::{half_name, original as original_name, screen_name, CODECS};
use commonty_photos_core::kept;
use commonty_photos_core::library::Item;
use commonty_storage::client::SharedChunk;
use commonty_storage::shared::{self, RefReader};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The album's space, as the app opens it for this account.
pub trait Space {
    fn names(&self) -> Vec<String>;
    fn get(&self, name: &str) -> Result<Vec<u8>, String>;
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn remove(&mut self, name: &str) -> Result<(), String>;
    /// Who wrote this file, as its signed entry says once checked against
    /// Write in the access record; None when nothing checked says.
    fn author(&self, name: &str) -> Option<[u8; 32]>;
    fn commit(&mut self) -> Result<(), String>;
    /// Grant the album's readers exactly these bundles of this account's
    /// own space, and no others of it; the name of that space.
    fn grant(&self, bundles: &[[u8; 32]]) -> Result<[u8; 32], String>;
    /// This account.
    fn me(&self) -> [u8; 32];
}

/// One photo in the album, as every member's device reads it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shared {
    #[serde(with = "hex32")]
    pub id: [u8; 32],
    // who added it, and the space its bytes are in
    #[serde(with = "hex32")]
    pub by: [u8; 32],
    #[serde(with = "hex32")]
    pub storage: [u8; 32],
    pub taken: i64,
    #[serde(default)]
    pub offset_minutes: i16,
    pub width: u32,
    pub height: u32,
    pub media: u8,
    #[serde(default)]
    pub duration_ms: u32,
    pub kind: String,
    // each file's chunks (commonty_storage::shared), hex
    original: String,
    screen: String,
    #[serde(default)]
    half: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Original,
    Screen,
    Half,
}

fn entry_name(id: &[u8; 32]) -> String { format!("e/{}", hex::encode(id)) }

/// Every entry of the album, newest first. One that does not read, or whose
/// `by` is not the member who signed it, is left out, never guessed at.
pub fn entries(space: &dyn Space) -> Vec<Shared> {
    let mut all: Vec<Shared> = space
        .names()
        .into_iter()
        .filter(|n| n.starts_with("e/"))
        .filter_map(|n| {
            let e = serde_json::from_slice::<Shared>(&space.get(&n).ok()?).ok()?;
            (entry_name(&e.id) == n && space.author(&n) == Some(e.by)).then_some(e)
        })
        .collect();
    all.sort_by(|a, b| b.taken.cmp(&a.taken).then(a.id.cmp(&b.id)));
    all
}

/// This account's photos in the library on this device, by entry id.
pub type Library<'a> = &'a dyn Fn(&[u8; 32]) -> Option<Item>;
/// This account's storage's `Client::shared_chunks`.
pub type SharedOf<'a> = &'a mut dyn FnMut(&str) -> Result<Vec<SharedChunk>, String>;

// What this account grants: the bundles of its own photos that are in the
// album, worked out here from its own library and storage, never from what
// an entry says (any member can write an entry, and one naming this account
// must not open this account's space). An entry counts only when this
// account signed it and the photo is in its library.
fn mine(space: &dyn Space, library: Library, shared_of: SharedOf, leaving: &BTreeSet<[u8; 32]>, adding: &[&Item]) -> Result<Vec<[u8; 32]>, String> {
    let me = space.me();
    let mut ids: BTreeSet<[u8; 32]> = entries(space).iter().filter(|e| e.by == me).map(|e| e.id).collect();
    ids.extend(adding.iter().map(|i| i.id));
    let mut all = BTreeSet::new();
    for id in ids.difference(leaving) {
        let item = match adding.iter().find(|i| i.id == *id) {
            Some(i) => (*i).clone(),
            None => match library(id) {
                Some(i) => i,
                None => continue,
            },
        };
        for name in [original_name(&item.content), screen_name(&item.id)] {
            all.extend(shared::bundles(&shared_of(&name)?));
        }
        if let Ok(half) = shared_of(&half_name(&item.id)) {
            all.extend(shared::bundles(&half));
        }
    }
    Ok(all.into_iter().collect())
}

// an entry for `item`, its files as this account's storage hands them out
fn make(item: &Item, me: [u8; 32], storage: [u8; 32], shared_of: &mut dyn FnMut(&str) -> Result<Vec<SharedChunk>, String>) -> Result<Shared, String> {
    let file = |c: Vec<SharedChunk>| hex::encode(shared::encode(&c));
    Ok(Shared {
        id: item.id,
        by: me,
        storage,
        taken: item.taken,
        offset_minutes: item.offset_minutes,
        width: item.width,
        height: item.height,
        media: item.media,
        duration_ms: item.duration_ms,
        kind: item.kind.clone(),
        original: file(shared_of(&original_name(&item.content))?),
        screen: file(shared_of(&screen_name(&item.id))?),
        // a photo kept before halves were made has none
        half: shared_of(&half_name(&item.id)).ok().map(file),
    })
}

/// Add these of this account's photos: the readers are granted their
/// bundles first, so no entry is ever seen before it can be read.
pub fn add(space: &mut dyn Space, library: Library, items: &[&Item], shared_of: SharedOf) -> Result<(), String> {
    let me = space.me();
    let mut new = items.iter().map(|i| make(i, me, [0; 32], shared_of)).collect::<Result<Vec<_>, _>>()?;
    let storage = space.grant(&mine(space, library, shared_of, &BTreeSet::new(), items)?)?;
    for e in &mut new {
        e.storage = storage;
    }
    for e in &new {
        space.put(&entry_name(&e.id), &serde_json::to_vec(e).map_err(|e| e.to_string())?)?;
    }
    space.commit()
}

/// Take these photos out of the album (never out of anyone's library). The
/// grant for this account's own goes at once; another adder's device takes
/// its grant back at its next `refresh`.
pub fn remove(space: &mut dyn Space, library: Library, ids: &[[u8; 32]], shared_of: SharedOf) -> Result<(), String> {
    let gone: BTreeSet<[u8; 32]> = ids.iter().copied().collect();
    for id in &gone {
        space.remove(&entry_name(id))?;
    }
    space.commit()?;
    space.grant(&mine(space, library, shared_of, &BTreeSet::new(), &[])?)?;
    Ok(())
}

/// Bring this account's entries up to where its storage keeps their
/// chunks now (cleanup moves chunks between bundles), and grant exactly
/// what they name: nothing more of this account's space stays readable.
pub fn refresh(space: &mut dyn Space, library: Library, shared_of: SharedOf) -> Result<(), String> {
    let me = space.me();
    let mine_now: Vec<Shared> = entries(space).into_iter().filter(|e| e.by == me).collect();
    let mut changed = Vec::new();
    for e in &mine_now {
        let Some(item) = library(&e.id) else { continue };
        let again = make(&item, me, e.storage, shared_of)?;
        if again != *e {
            changed.push(again);
        }
    }
    // granted before the entries that name them are written; the old bundles
    // are no longer named once they are, and the grant below drops them
    let granted = mine(space, library, shared_of, &BTreeSet::new(), &[])?;
    space.grant(&granted)?;
    if !changed.is_empty() {
        for e in &changed {
            space.put(&entry_name(&e.id), &serde_json::to_vec(e).map_err(|e| e.to_string())?)?;
        }
        space.commit()?;
    }
    Ok(())
}

/// One file of an entry, read from the boxes through the album's grant
/// (`reader` reaches the adder's space, `Shared::storage`). The original
/// comes back as it was taken, from its kept form.
pub fn read(e: &Shared, which: Which, reader: &RefReader) -> Result<Vec<u8>, String> {
    let chunks = |h: &str| hex::decode(h).map_err(|e| e.to_string()).and_then(|b| shared::decode(&b).map_err(|e| e.to_string()));
    match which {
        Which::Original => kept::restore(&reader.read(&chunks(&e.original)?).map_err(|e| e.to_string())?, &CODECS),
        Which::Screen => reader.read(&chunks(&e.screen)?).map_err(|e| e.to_string()),
        Which::Half => match &e.half {
            Some(h) => reader.read(&chunks(h)?).map_err(|e| e.to_string()),
            None => reader.read(&chunks(&e.screen)?).map_err(|e| e.to_string()),
        },
    }
}

mod hex32 {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &[u8; 32], s: S) -> Result<S::Ok, S::Error> { s.serialize_str(&hex::encode(v)) }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 32], D::Error> {
        let t = String::deserialize(d)?;
        hex::decode(&t).ok().and_then(|b| b.try_into().ok()).ok_or_else(|| serde::de::Error::custom("not 32 bytes of hex"))
    }
}
