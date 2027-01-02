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
//!   name     the album's name (Named, JSON): taken only from its maker
//!            (the album's thing is made from the maker's account, `make_thing`)
//!            or a member who may manage it
//!   e/<id>   one entry (Shared, JSON)
//!   t/<id>   its grid tile (512 px JPEG): the one thing an album keeps of
//!            its own, since a library's tiles are packed by month and a
//!            pack cannot be shared without its neighbours
use crate::library::{half_name, original as original_name, screen_name, CODECS, MOST_READ};
use commonty_photos_core::{kept, mp4};
use commonty_photos_core::library::Item;
use commonty_storage::shared::{self, RefReader, SharedFile};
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
    // how sure the date is (dates.rs): left out of one known to the minute
    #[serde(default, skip_serializing_if = "to_the_minute")]
    pub sure: u8,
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
    // the BLAKE3 hash of its grid tile (t/<id>), which its adder wrote
    #[serde(default)]
    pub tile: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Original,
    Screen,
    Half,
}

fn entry_name(id: &[u8; 32]) -> String { format!("e/{}", hex::encode(id)) }
fn tile_name(id: &[u8; 32]) -> String { format!("t/{}", hex::encode(id)) }

#[derive(Serialize, Deserialize)]
struct Named {
    name: String,
    // what the maker's account made the album's thing from
    #[serde(default)]
    nonce: Option<String>,
}

fn thing_of(maker: &[u8; 32], nonce: &[u8; 32]) -> [u8; 32] {
    let mut h = blake3::Hasher::new_derive_key("commonty photos album thing v1");
    h.update(maker);
    h.update(nonce);
    *h.finalize().as_bytes()
}

/// A new album's thing, made from its maker's account and a random nonce:
/// only that account can show it made the album (`put_name`, `name`).
pub fn make_thing(maker: &[u8; 32], nonce: [u8; 32]) -> ([u8; 32], [u8; 32]) {
    (thing_of(maker, &nonce), nonce)
}

/// Name the album: its maker with the nonce its thing was made from, or a
/// member who may manage it with none.
pub fn put_name(space: &mut dyn Space, name: &str, nonce: Option<[u8; 32]>) -> Result<(), String> {
    let named = Named { name: name.chars().take(200).collect(), nonce: nonce.map(hex::encode) };
    space.put("name", &serde_json::to_vec(&named).map_err(|e| e.to_string())?)
}

/// The album's name, only as its maker or a member who may manage it
/// (`may_manage`) wrote it; none for anyone else's.
pub fn name(space: &dyn Space, thing: &[u8; 32], may_manage: &dyn Fn(&[u8; 32]) -> bool) -> Option<String> {
    let author = space.author("name")?;
    let named: Named = serde_json::from_slice(&space.get("name").ok()?).ok()?;
    let maker = named.nonce.as_deref().and_then(|n| hex::decode(n).ok()).and_then(|n| <[u8; 32]>::try_from(n).ok())
        .is_some_and(|n| thing_of(&author, &n) == *thing);
    (maker || may_manage(&author)).then(|| named.name.chars().take(200).collect())
}

/// An entry's grid tile: only the one its adder wrote, with the hash the
/// entry names.
pub fn tile(space: &dyn Space, e: &Shared) -> Option<Vec<u8>> {
    let name = tile_name(&e.id);
    if space.author(&name) != Some(e.by) {
        return None;
    }
    let bytes = space.get(&name).ok()?;
    (Some(blake3::hash(&bytes).to_hex().to_string()) == e.tile).then_some(bytes)
}

/// This device's grid tiles (512 px), by entry id.
pub type Tiles<'a> = &'a dyn Fn(&[u8; 32]) -> Option<Vec<u8>>;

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
/// This account's storage's `Client::shared_file`.
pub type SharedOf<'a> = &'a mut dyn FnMut(&str) -> Result<SharedFile, String>;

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
            all.extend(shared::bundles(&shared_of(&name)?.chunks));
        }
        if let Ok(half) = shared_of(&half_name(&item.id)) {
            all.extend(shared::bundles(&half.chunks));
        }
    }
    Ok(all.into_iter().collect())
}

/// The stored files an album's entry for `item` points at; a photo kept
/// before halves were made has no last one
pub fn files(item: &Item) -> [String; 3] {
    [original_name(&item.content), screen_name(&item.id), half_name(&item.id)]
}

fn to_the_minute(n: &u8) -> bool { *n == 0 }
/// When a photo was taken, as its entry says it: no surer than it is known.
pub fn when(item: &Item) -> (i64, i16, u8) { (item.taken, item.offset_minutes, commonty_photos_core::dates::date(item).sure as u8) }

// an entry for `item`, its files as this account's storage hands them out
fn make(item: &Item, me: [u8; 32], storage: [u8; 32], shared_of: SharedOf) -> Result<Shared, String> {
    let file = |f: SharedFile| hex::encode(shared::encode(&f));
    Ok(Shared {
        id: item.id,
        by: me,
        storage,
        taken: item.taken,
        offset_minutes: item.offset_minutes,
        sure: when(item).2,
        width: item.width,
        height: item.height,
        media: item.media,
        duration_ms: item.duration_ms,
        kind: item.kind.clone(),
        original: file(shared_of(&original_name(&item.content))?),
        screen: file(shared_of(&screen_name(&item.id))?),
        // a photo kept before halves were made has none
        half: shared_of(&half_name(&item.id)).ok().map(file),
        tile: None,
    })
}

/// Add these of this account's photos: the readers are granted their
/// bundles first, so no entry is ever seen before it can be read.
pub fn add(space: &mut dyn Space, library: Library, items: &[&Item], tiles: Tiles, shared_of: SharedOf) -> Result<(), String> {
    let me = space.me();
    let mut new = items.iter().map(|i| make(i, me, [0; 32], shared_of)).collect::<Result<Vec<_>, _>>()?;
    let storage = space.grant(&mine(space, library, shared_of, &BTreeSet::new(), items)?)?;
    for e in &mut new {
        e.storage = storage;
    }
    for e in &mut new {
        if let Some(t) = tiles(&e.id) {
            e.tile = Some(blake3::hash(&t).to_hex().to_string());
            space.put(&tile_name(&e.id), &t)?;
        }
        space.put(&entry_name(&e.id), &serde_json::to_vec(e).map_err(|e| e.to_string())?)?;
    }
    space.commit()
}

/// Take these photos out of the album (never out of anyone's library). The
/// grant for this account's own goes at once; another adder's device takes
/// its grant back at its next `refresh`.
pub fn remove(space: &mut dyn Space, library: Library, ids: &[[u8; 32]], shared_of: SharedOf) -> Result<(), String> {
    let gone: BTreeSet<[u8; 32]> = ids.iter().copied().collect();
    let names = space.names();
    for id in &gone {
        space.remove(&entry_name(id))?;
        if names.contains(&tile_name(id)) {
            space.remove(&tile_name(id))?;
        }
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
        let mut again = make(&item, me, e.storage, shared_of)?;
        again.tile = e.tile.clone();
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
/// (`reader` reaches the adder's space, `Shared::storage`, and is bound to
/// it). The original
/// comes back as it was taken, from its kept form.
pub fn read(e: &Shared, which: Which, reader: &RefReader) -> Result<Vec<u8>, String> {
    let file = |h: &str| hex::decode(h).map_err(|e| e.to_string()).and_then(|b| shared::decode(&b).map_err(|e| e.to_string()));
    let got = |h: &str| reader.read(&file(h)?).map_err(|e| e.to_string());
    match which {
        Which::Original => kept::restore(&got(&e.original)?, &CODECS),
        Which::Screen => got(&e.screen),
        Which::Half => got(e.half.as_deref().unwrap_or(&e.screen)),
    }
}

/// Part of an entry's original in its kept form, so that one of any size can
/// be read without being held (photos core, export/original.rs).
pub fn kept_range(e: &Shared, reader: &RefReader, start: u64, len: u64) -> Result<Vec<u8>, String> {
    let file = hex::decode(&e.original).map_err(|e| e.to_string()).and_then(|b| shared::decode(&b).map_err(|e| e.to_string()))?;
    reader.range(&file, start, len).map_err(|e| e.to_string())
}

/// A shared video as it plays (photos.md, Browsing: by ranges): its
/// original's chunks, where the playable file starts in the kept form (a
/// streamable kept form is itself playable), and that file's length.
#[derive(Clone, Debug)]
pub struct Video {
    file: SharedFile,
    at: u64,
    pub total: u64,
}

/// An entry's video, from its kept form's header alone (the first chunk).
pub fn video(e: &Shared, reader: &RefReader) -> Result<Video, String> {
    if e.media != 1 { return Err("not a video".into()); }
    let file = hex::decode(&e.original).map_err(|e| e.to_string()).and_then(|b| shared::decode(&b).map_err(|e| e.to_string()))?;
    let head = reader.range(&file, 0, kept::HEAD as u64).map_err(|e| e.to_string())?;
    let (codec, total) = kept::head(&head)?;
    if codec != kept::STORED && codec != mp4::ID { return Err("not a video kept to play".into()); }
    let at = kept::HEAD as u64 + mp4::playable_at(codec);
    // the kept form is exactly its header and the playable file
    if at.checked_add(total) != Some(shared::length(&file).map_err(|e| e.to_string())?) || total == 0 {
        return Err("a damaged shared video".into());
    }
    Ok(Video { file, at, total })
}

impl Video {
    /// Its playable file's bytes from `start`, at most `len` and MOST_READ:
    /// only the chunks covering them are read.
    pub fn range(&self, reader: &RefReader, start: u64, len: u64) -> Result<Vec<u8>, String> {
        if start >= self.total { return Err("past the video's end".into()); }
        let len = len.min(MOST_READ).min(self.total - start);
        reader.range(&self.file, self.at + start, len).map_err(|e| e.to_string())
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

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::boxes::{MemStore, PieceStore};
    use commonty_storage::client::Client;
    use commonty_storage::keys::Keys;
    use std::sync::Arc;

    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> { [&((body.len() + 8) as u32).to_be_bytes()[..], kind, body].concat() }
    // a phone's MP4: ftyp, ~9 MB of media, then its index pointing into it
    fn phone_video() -> Vec<u8> {
        let ftyp = bx(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
        let media: Vec<u8> = (0..9_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        let mdat = bx(b"mdat", &media);
        let chunk0 = (ftyp.len() + 8) as u32;
        let stco = bx(b"stco", &[&[0u8; 4][..], &2u32.to_be_bytes(), &chunk0.to_be_bytes(), &(chunk0 + 4_000_000).to_be_bytes()].concat());
        let moov = bx(b"moov", &bx(b"trak", &bx(b"mdia", &bx(b"minf", &bx(b"stbl", &stco)))));
        [ftyp, mdat, moov].concat()
    }

    // A shared video plays by ranges (photos.md, Browsing): its kept form's
    // header says where the playable file starts; a range gives exactly the
    // playable file's bytes, streamable or kept as it came, and a kept form
    // that is not a video's, or does not add up, plays nothing.
    #[test]
    fn a_shared_video_plays_by_ranges() {
        let dir = tempfile::tempdir().unwrap();
        let keys = Keys::generate().unwrap();
        let owner = keys.owner();
        let mut c = Client::create(&dir.path().join("dev"), "laptop", keys).unwrap();
        let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        for (i, b) in boxes.iter().enumerate() {
            c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
        }
        let original = phone_video();
        let streamable = kept::keep_streamable(&original, &mp4::Faststart);
        assert_eq!(kept::head(&streamable).unwrap().0, mp4::ID);
        let playable = &streamable[kept::HEAD + 8..];
        c.put("photos/o/fast", &streamable).unwrap();
        c.put("photos/o/stored", &kept::keep(&original, &[])).unwrap();
        let mut long = kept::keep(&original, &[]);
        long[5..13].copy_from_slice(&(original.len() as u64 + 1).to_be_bytes());
        c.put("photos/o/long", &long).unwrap();
        c.sync().unwrap();
        let reader = RefReader::new(owner, boxes.iter().enumerate().map(|(i, b)| (100 + i as u64, b.clone() as Arc<dyn PieceStore>)).collect());
        let mut entry = |name: &str, media: u8| Shared {
            id: [1; 32], by: [2; 32], storage: owner, taken: 0, offset_minutes: 0, sure: 0, width: 1920, height: 1080, media, duration_ms: 9000,
            kind: "mp4".into(), original: hex::encode(shared::encode(&c.shared_file(name).unwrap())), screen: String::new(), half: None, tile: None,
        };
        for (name, file) in [("photos/o/fast", playable), ("photos/o/stored", &original[..])] {
            let v = video(&entry(name, 1), &reader).unwrap();
            assert_eq!(v.total, original.len() as u64);
            for (at, len) in [(0u64, 1u64 << 20), (4_500_000, 65_536), (v.total - 10, 1 << 20)] {
                let end = (at + len).min(v.total) as usize;
                assert_eq!(v.range(&reader, at, len).unwrap(), file[at as usize..end], "{name} {at}+{len}");
            }
            assert_eq!(v.range(&reader, 0, u64::MAX).unwrap().len() as u64, MOST_READ, "at most MOST_READ at once");
            assert!(v.range(&reader, v.total, 1).is_err(), "past its end");
        }
        // the streamable form starts with its index, so it plays from its first bytes
        assert_eq!(&playable[4..8], b"ftyp");
        assert!(playable[..2048].windows(4).any(|w| w == b"moov"));
        assert!(video(&entry("photos/o/fast", 0), &reader).is_err(), "a photo's entry is not a video");
        assert!(video(&entry("photos/o/long", 1), &reader).is_err(), "a kept form shorter than it says");
        let mut other = entry("photos/o/fast", 1);
        other.storage = [9; 32];
        assert!(video(&other, &RefReader::new([9; 32], Default::default())).is_err(), "another owner's file");
    }
}
