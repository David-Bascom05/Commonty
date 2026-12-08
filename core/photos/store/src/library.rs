//! The library on a device: read from this device's copy first, kept in step
//! with the account's storage, and added to by uploads, which make the
//! renditions here and never lose an original (library::Library::place).
use crate::cache::{Disk, Memory};
use commonty_photos_core::index::{self, Entry};
use commonty_photos_core::kept::{self, Kind};
use commonty_photos_core::library::{self as core, Item, Keep, Library, View};
use commonty_photos_core::pack::{self, Size};
use commonty_photos_core::{exif, fingerprint, mp4};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

/// The account's storage, as the app gives it.
pub trait Blobs: Sync {
    fn get(&self, name: &str) -> Result<Vec<u8>, String>;
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
    fn list(&self, prefix: &str) -> Result<Vec<String>, String>;
}

/// One file to add: its name, bytes, where it came from and its file time.
pub struct Upload {
    pub name: String,
    pub bytes: Vec<u8>,
    pub from: Option<String>,
    pub modified: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    // a new entry; `shared` when its bytes were already kept, identical
    Entry { id: [u8; 32], shared: bool },
    Failed(String),
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Packs {
    // (size, month) -> its packs, in order
    names: BTreeMap<String, Vec<String>>,
    // size + entry id -> the pack holding its tile
    at: BTreeMap<String, String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Local {
    lib: Library,
    packs: Packs,
}

#[derive(Serialize, Deserialize)]
struct Albums {
    albums: BTreeMap<String, core::Album>,
    trash_days: u32,
}

pub struct Photos {
    disk: Disk,
    tiles: Memory,
    screens: Memory,
    fp_key: [u8; 32],
    lib: Library,
    packs: Packs,
}

const STATE: &str = "photos/state";
fn shard(month: u32) -> String { format!("photos/lib/{month}") }
fn original(content: &str) -> String { format!("photos/o/{content}") }
pub fn screen_name(id: &[u8; 32]) -> String { format!("photos/s/{}", hex::encode(id)) }
fn at_key(size: Size, id: &[u8; 32]) -> String { format!("{}/{}", size.name(), hex::encode(id)) }
fn month_of(i: &Item) -> u32 { core::entry(i).month() }

impl Photos {
    /// This device's copy, at once, without the network.
    pub fn open(dir: &Path, key: [u8; 32], fp_key: [u8; 32]) -> Result<Photos, String> {
        let disk = Disk::new(dir, key)?;
        let local: Local = disk.get(STATE).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Ok(Photos { disk, tiles: Memory::new(512 << 20), screens: Memory::new(256 << 20), fp_key, lib: local.lib, packs: local.packs })
    }

    fn save(&self) -> Result<(), String> {
        let local = Local { lib: self.lib.clone(), packs: self.packs.clone() };
        self.disk.put(STATE, &serde_json::to_vec(&local).map_err(|e| e.to_string())?)
    }

    pub fn library(&self) -> &Library { &self.lib }

    /// Take the account's library from storage (another device's uploads),
    /// and every grid pack this device lacks.
    pub fn refresh(&mut self, b: &dyn Blobs) -> Result<(), String> {
        let mut lib = Library::default();
        for name in b.list("photos/lib/")? {
            let items: Vec<Item> = serde_json::from_slice(&b.get(&name)?).map_err(|e| e.to_string())?;
            for i in items { lib.add(i)?; }
        }
        if let Ok(bytes) = b.get("photos/albums") {
            let a: Albums = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            lib.albums = a.albums;
            lib.trash_days = a.trash_days;
        }
        let mut packs = Packs::default();
        let mut names = b.list("photos/p/")?;
        names.sort_by_key(|n| { let (head, num) = n.rsplit_once('-').unwrap_or((n, "0")); (head.to_string(), num.parse::<u64>().unwrap_or(0)) });
        for name in names {
            let rest = name.trim_start_matches("photos/p/");
            let Some((size, file)) = rest.split_once('/') else { continue };
            let Some((month, _)) = file.rsplit_once('-') else { continue };
            packs.names.entry(format!("{size}/{month}")).or_default().push(name.clone());
            let bytes = match self.disk.get(&name) {
                Some(have) => have,
                None => { let got = b.get(&name)?; self.disk.put(&name, &got)?; got }
            };
            for (id, _) in pack::table(&bytes)? { packs.at.insert(format!("{size}/{}", hex::encode(id)), name.clone()); }
        }
        self.lib = lib;
        self.packs = packs;
        self.save()
    }

    fn write_months(&self, b: &dyn Blobs, months: &BTreeSet<u32>) -> Result<(), String> {
        for m in months {
            let items: Vec<&Item> = self.lib.items.values().filter(|i| month_of(i) == *m).collect();
            b.put(&shard(*m), &serde_json::to_vec(&items).map_err(|e| e.to_string())?)?;
        }
        Ok(())
    }
    fn write_albums(&self, b: &dyn Blobs) -> Result<(), String> {
        let a = Albums { albums: self.lib.albums.clone(), trash_days: self.lib.trash_days };
        b.put("photos/albums", &serde_json::to_vec(&a).map_err(|e| e.to_string())?)
    }

    /// Add files. Work that needs no decision (fingerprints, kept forms,
    /// renditions, details) runs on every core; then each is placed in turn.
    pub fn add(&mut self, b: &dyn Blobs, files: Vec<Upload>, now: i64) -> Result<Vec<Added>, String> {
        struct Made { up: Upload, fp: [u8; 32], kept: Vec<u8>, renditions: Option<commonty_photos_render::Renditions>, details: exif::Details, kind: Kind }
        let made: Vec<Made> = files.into_par_iter().map(|up| {
            let kind = kept::sniff(&up.bytes);
            let fp = fingerprint::of(&self.fp_key, &up.bytes);
            let kept = match kind {
                Kind::Jpeg => kept::keep(&up.bytes, &[&commonty_photos_codecs::lepton::Lepton]),
                Kind::Video => kept::keep_streamable(&up.bytes, &mp4::Faststart),
                _ => kept::keep(&up.bytes, &[]),
            };
            let renditions = commonty_photos_render::make(&up.bytes).ok();
            let details = exif::read(&up.bytes);
            Made { up, fp, kept, renditions, details, kind }
        }).collect();
        let mut out = Vec::new();
        let mut months = BTreeSet::new();
        let mut tiles: BTreeMap<(&'static str, u32), Vec<([u8; 32], Vec<u8>)>> = BTreeMap::new();
        for m in made {
            let bytes = m.up.bytes.len() as u64;
            let up = &m.up;
            let place = self.lib.place(&m.fp, bytes, |content| {
                let stored = b.get(&original(content))?;
                Ok(kept::restore(&stored, &[&commonty_photos_codecs::lepton::Lepton, &mp4::Faststart])? == up.bytes)
            });
            let (content, shared) = match place {
                Keep::Same(c) => (c, true),
                Keep::New(c) => {
                    if let Err(e) = b.put(&original(&c), &m.kept) { out.push(Added::Failed(format!("{}: {e}", up.name))); continue; }
                    (c, false)
                }
            };
            let id: [u8; 32] = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
            let (width, height) = m.renditions.as_ref().map(|r| (r.width, r.height))
                .unwrap_or((m.details.width.unwrap_or(0), m.details.height.unwrap_or(0)));
            let media = match m.kind { Kind::Video => 1, Kind::RawTiff => 2, Kind::Gif => 3, _ => 0 };
            let lower = up.name.to_lowercase();
            let item = Item {
                id, fp: m.fp, content, taken: m.details.taken.unwrap_or(up.modified), offset_minutes: m.details.offset_minutes.unwrap_or(0),
                bytes, width, height, media, duration_ms: 0, name: up.name.clone(),
                kind: format!("{:?}", m.kind).to_lowercase(), camera: m.details.camera.clone(),
                place: match (m.details.lat, m.details.lon) { (Some(lat), Some(lon)) => Some(core::Place { lat, lon }), _ => None },
                caption: None, screenshot: lower.contains("screenshot"), favourite: false, hidden: false, trashed: None, edits: None,
                from: up.from.clone(),
            };
            let month = month_of(&item);
            if let Some(r) = &m.renditions {
                b.put(&screen_name(&id), &r.screen)?;
                self.disk.put(&screen_name(&id), &r.screen)?;
                tiles.entry((Size::Grid.name(), month)).or_default().push((id, r.grid.clone()));
                tiles.entry((Size::Grid2x.name(), month)).or_default().push((id, r.grid2x.clone()));
            }
            self.lib.add(item)?;
            months.insert(month);
            out.push(Added::Entry { id, shared });
        }
        for ((size, month), new) in tiles {
            let size = if size == Size::Grid.name() { Size::Grid } else { Size::Grid2x };
            self.add_tiles(b, size, month, new)?;
        }
        self.write_months(b, &months)?;
        let _ = now;
        self.save()?;
        Ok(out)
    }

    // the month's last pack, with the new tiles, laid out again from there:
    // earlier packs are never rewritten
    fn add_tiles(&mut self, b: &dyn Blobs, size: Size, month: u32, new: Vec<([u8; 32], Vec<u8>)>) -> Result<(), String> {
        let key = format!("{}/{month}", size.name());
        let names = self.packs.names.get(&key).cloned().unwrap_or_default();
        let mut all: Vec<([u8; 32], Vec<u8>)> = Vec::new();
        let first = names.len().saturating_sub(1);
        if let Some(last) = names.last() {
            let bytes = self.pack_bytes(b, last)?;
            for (id, r) in pack::table(&bytes)? { all.push((id, bytes[r].to_vec())); }
        }
        all.extend(new);
        let sizes: Vec<([u8; 32], usize)> = all.iter().map(|(id, t)| (*id, t.len())).collect();
        let plan = pack::plan(month, size, &sizes);
        let by_id: BTreeMap<[u8; 32], &Vec<u8>> = all.iter().map(|(id, t)| (*id, t)).collect();
        let mut kept_names: Vec<String> = names[..first].to_vec();
        for (n, (_, ids)) in plan.iter().enumerate() {
            let name = format!("photos/p/{}/{month}-{}", size.name(), first + n);
            let thumbs: Vec<([u8; 32], &[u8])> = ids.iter().map(|id| (*id, by_id[id].as_slice())).collect();
            let bytes = pack::build(&thumbs);
            b.put(&name, &bytes)?;
            self.disk.put(&name, &bytes)?;
            self.tiles.forget(&name);
            for id in ids { self.packs.at.insert(at_key(size, id), name.clone()); }
            kept_names.push(name);
        }
        self.packs.names.insert(key, kept_names);
        Ok(())
    }

    fn pack_bytes(&self, b: &dyn Blobs, name: &str) -> Result<Arc<Vec<u8>>, String> {
        if let Some(hit) = self.tiles.get(name) { return Ok(hit); }
        let bytes = match self.disk.get(name) {
            Some(have) => have,
            None => { let got = b.get(name)?; self.disk.put(name, &got)?; got }
        };
        let bytes = Arc::new(bytes);
        self.tiles.put(name, bytes.clone());
        Ok(bytes)
    }

    /// A grid tile or the screen's picture, as JPEG: from memory, else this
    /// device's disk, else storage (and kept on the disk from then on).
    pub fn image(&self, b: &dyn Blobs, size: Size, id: &[u8; 32]) -> Result<Vec<u8>, String> {
        match size {
            Size::Screen => {
                let name = screen_name(id);
                if let Some(hit) = self.screens.get(&name) { return Ok(hit.to_vec()); }
                let bytes = match self.disk.get(&name) {
                    Some(have) => have,
                    None => { let got = b.get(&name)?; self.disk.put(&name, &got)?; got }
                };
                self.screens.put(&name, Arc::new(bytes.clone()));
                Ok(bytes)
            }
            _ => {
                let name = self.packs.at.get(&at_key(size, id)).ok_or("no tile for that photo")?;
                let pack = self.pack_bytes(b, name)?;
                let range = pack::table(&pack)?.into_iter().find(|(i, _)| i == id).map(|(_, r)| r).ok_or("no tile for that photo")?;
                Ok(pack[range].to_vec())
            }
        }
    }

    /// Bring a month's grid packs into memory ahead of the screen reaching it.
    pub fn prefetch(&self, b: &dyn Blobs, size: Size, month: u32) {
        for name in self.packs.names.get(&format!("{}/{month}", size.name())).cloned().unwrap_or_default() {
            let _ = self.pack_bytes(b, &name);
        }
    }

    /// The original, rebuilt byte for byte (for zooming past the screen
    /// picture, and export).
    pub fn original(&self, b: &dyn Blobs, id: &[u8; 32]) -> Result<Vec<u8>, String> {
        let item = self.lib.get(id).ok_or("no such photo")?;
        kept::restore(&b.get(&original(&item.content))?, &[&commonty_photos_codecs::lepton::Lepton, &mp4::Faststart])
    }

    pub fn summary(&self, view: View) -> Vec<index::Month> {
        let (summary, _) = self.lib.index(view);
        index::read_summary(&summary).unwrap_or_default()
    }

    pub fn month(&self, view: View, month: u32) -> Vec<Entry> {
        let mut out: Vec<Entry> = self.lib.entries(view).into_iter().filter(|e| e.month() == month).collect();
        out.sort_by(|a, b| b.taken.cmp(&a.taken).then(a.id.cmp(&b.id)));
        out
    }

    /// Change one entry, and write its month.
    pub fn change(&mut self, b: &dyn Blobs, id: &[u8; 32], f: impl FnOnce(&mut Library) -> Result<(), String>) -> Result<(), String> {
        let before = self.lib.get(id).map(month_of).ok_or("no such photo")?;
        f(&mut self.lib)?;
        let mut months = BTreeSet::from([before]);
        if let Some(i) = self.lib.get(id) { months.insert(month_of(i)); }
        self.write_months(b, &months)?;
        self.save()
    }

    /// Change albums or the Trash setting.
    pub fn albums(&mut self, b: &dyn Blobs, f: impl FnOnce(&mut Library) -> Result<(), String>) -> Result<(), String> {
        f(&mut self.lib)?;
        self.write_albums(b)?;
        self.save()
    }

    /// Take what Trash's time is up for (or all of it), save the library,
    /// and only then free stored bytes no entry still refers to, counted
    /// again from the saved library (photos.md, Duplicates).
    pub fn purge(&mut self, b: &dyn Blobs, now: i64, all: bool) -> Result<usize, String> {
        let gone = self.lib.purge(now, all);
        if gone.is_empty() { return Ok(0); }
        let months: BTreeSet<u32> = gone.iter().map(month_of).collect();
        self.write_months(b, &months)?;
        self.write_albums(b)?;
        self.save()?;
        let contents: Vec<String> = gone.iter().map(|i| i.content.clone()).collect();
        for c in self.lib.unreferenced(&contents) { b.delete(&original(&c))?; }
        for i in &gone {
            let _ = b.delete(&screen_name(&i.id));
            self.disk.remove(&screen_name(&i.id));
            self.screens.forget(&screen_name(&i.id));
        }
        Ok(gone.len())
    }

    pub fn is_empty(&self) -> bool { self.lib.items.is_empty() }
}

#[cfg(test)]
mod tests;
