//! Storage in memory as Photos' tests want it: files that keep their history,
//! and the person's records on a box, with every device of a test in one world.
#![allow(dead_code)]
use commonty_photos_store::facts::{indexes, Facts, APP};
use commonty_photos_store::letting::{Old, Originals, There};
use commonty_photos_store::parts::Needs;
use commonty_photos_store::{Blobs, Photos};
use commonty_records_store::app::Indexes;
use commonty_records_store::home::Home;
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};

/// A test's devices, each in a folder of its own, and the box their records go over
#[derive(Default)]
pub struct World { pub records: MemStore, pub homes: Mutex<BTreeMap<PathBuf, Arc<Home>>>, dirs: Mutex<Vec<tempfile::TempDir>> }

impl World {
    /// A folder that lasts as long as the world.
    pub fn dir(&self) -> PathBuf {
        let d = tempfile::TempDir::new().unwrap();
        let path = d.path().to_path_buf();
        self.dirs.lock().unwrap().push(d);
        path
    }
    pub fn home(&self, dir: &Path) -> Arc<Home> {
        let mut homes = self.homes.lock().unwrap();
        homes.entry(dir.into()).or_insert_with(|| {
            let mut ring = Ring::default();
            ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
            let who = *blake3::hash(dir.to_string_lossy().as_bytes()).as_bytes();
            let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&who)), "personal");
            Arc::new(Home::open(&dir.join("records"), keys, Box::new(|_| Standing::Now), indexes(Indexes::default())).unwrap())
        }).clone()
    }
    pub fn facts(&self, dir: &Path) -> Facts {
        let app = self.home(dir).app(APP);
        Facts::new(move || Ok(app.clone()))
    }
    /// This device's records sent, and the others' read.
    pub fn sync(&self, dir: &Path) {
        let boxes: [&dyn PieceStore; 1] = [&self.records];
        self.home(dir).sync(&boxes).unwrap().ended.unwrap();
    }
    /// What every device wrote is on every device.
    pub fn sync_all(&self) {
        let all: Vec<PathBuf> = self.homes.lock().unwrap().keys().cloned().collect();
        for _ in 0..2 { for dir in &all { self.sync(dir); } }
    }
    /// The program on that device ended.
    pub fn stop(&self, dir: &Path) { if let Some(h) = self.homes.lock().unwrap().remove(dir) { h.close(); } }
}

#[derive(Clone)]
pub struct Version { pub id: String, pub bytes: Vec<u8>, pub saved: i64 }
#[derive(Default)]
pub struct File { pub now: Option<Version>, pub old: Vec<Version> }

pub struct Mem {
    pub files: Mutex<BTreeMap<String, File>>,
    pub n: AtomicU64,
    /// the clock its files are saved by
    pub now: AtomicI64,
    pub world: Arc<World>,
    /// what `Originals` answers
    pub deaf: AtomicBool,
    /// not everybody was heard, though nothing went away since
    pub half: AtomicBool,
    pub shared: Mutex<Result<BTreeSet<[u8; 32]>, String>>,
}

impl Default for Mem { fn default() -> Mem { Mem { files: Mutex::default(), n: AtomicU64::new(1), now: AtomicI64::new(0), world: Arc::default(), deaf: AtomicBool::new(false), half: AtomicBool::new(false), shared: Mutex::new(Ok(BTreeSet::new())) } } }

impl Mem {
    pub fn of(&self) -> MutexGuard<'_, BTreeMap<String, File>> { self.files.lock().unwrap() }
    pub fn is_empty(&self) -> bool { self.of().values().all(|f| f.now.is_none()) }
    pub fn names(&self) -> Vec<String> { self.of().iter().filter(|(_, f)| f.now.is_some()).map(|(n, _)| n.clone()).collect() }
    pub fn stamp(&self, name: &str) -> Option<String> { self.of().get(name)?.now.as_ref().map(|v| v.id.clone()) }
}

impl Blobs for Mem {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.of().get(name).and_then(|f| f.now.as_ref()).map(|v| v.bytes.clone()).ok_or_else(|| "no such file".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let id = self.n.fetch_add(1, SeqCst).to_string();
        let mut all = self.of();
        let f = all.entry(name.into()).or_default();
        f.old.extend(f.now.replace(Version { id, bytes: bytes.to_vec(), saved: self.now.load(SeqCst) }));
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), String> { if let Some(f) = self.of().get_mut(name) { f.old.extend(f.now.take()); } Ok(()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.of().iter().filter(|(k, _)| k.starts_with(prefix)).filter_map(|(k, f)| Some((k.clone(), f.now.as_ref()?.id.clone()))).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}

impl Originals for Mem {
    fn heard_all(&self) -> bool { self.world.sync_all(); !self.deaf.load(SeqCst) && !self.half.load(SeqCst) }
    fn heard(&self) -> bool { !self.deaf.load(SeqCst) }
    fn needs(&self) -> Result<Needs, String> { self.shared.lock().unwrap().clone().map(|photos| Needs { photos, ..Needs::default() }) }
    fn versions(&self, name: &str) -> Result<Vec<There>, String> {
        Ok(self.of().get(name).and_then(|f| f.now.as_ref()).map(|v| There { version: v.id.clone(), saved: v.saved }).into_iter().collect())
    }
    fn let_go(&self, name: &str, version: &str) -> Result<bool, String> {
        if self.stamp(name).as_deref() != Some(version) { return Ok(false); }
        self.delete(name).map(|()| true)
    }
    fn history(&self, name: &str) -> Result<Vec<Old>, String> {
        Ok(self.of().get(name).map(|f| f.old.iter().rev().map(|v| Old { version: v.id.clone(), size: v.bytes.len() as u64 }).collect()).unwrap_or_default())
    }
    fn old_range(&self, name: &str, version: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        let all = self.of();
        let v = all.get(name).and_then(|f| f.old.iter().find(|v| v.id == version)).ok_or("no such version")?;
        let at = |n: u64| usize::try_from(n).unwrap_or(usize::MAX).min(v.bytes.len());
        Ok(v.bytes[at(offset)..at(offset.saturating_add(len))].to_vec())
    }
    fn put_back(&self, name: &str, version: &str) -> Result<(), String> {
        let bytes = self.old_range(name, version, 0, u64::MAX)?;
        self.put(name, &bytes)
    }
}

/// Photos on one device; `refresh` first brings every device's records to all.
pub struct Device { pub p: Photos, pub world: Arc<World>, pub dir: PathBuf }
impl Device {
    pub fn refresh(&mut self, b: &dyn Blobs) -> Result<(), String> { self.world.sync_all(); self.p.refresh(b) }
}
impl Deref for Device { type Target = Photos; fn deref(&self) -> &Photos { &self.p } }
impl DerefMut for Device { fn deref_mut(&mut self) -> &mut Photos { &mut self.p } }

pub fn device(b: &Mem, dir: &Path) -> Device { Device { p: Photos::open(dir, [3; 32], [9; 32], b.world.facts(dir)).unwrap(), world: b.world.clone(), dir: dir.into() } }

pub fn jpeg(seed: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(640, 480, |x, y| image::Rgb([(x + seed) as u8, (y * 3) as u8, (seed * 7) as u8]));
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 85).encode(img.as_raw(), 640, 480, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}
