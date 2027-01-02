//! The library on a device: read from this device's copy first, kept in step
//! with the account's storage, and added to by uploads, which make the
//! renditions here and never lose an original (photos.md, Duplicates).
//!
//! Every entry is its own object in storage, written only when that entry
//! changes: a device never writes another's entries from its own, possibly
//! stale, view. Freeing an original is a separate pass (`gc`) that re-reads
//! the whole library from storage first, and only frees what was marked
//! unreferenced at least GRACE ago; uploads and restores never lean on an
//! original that is marked. A device writes only when its view of storage
//! is at most LAG old; GRACE is more than twice LAG, so anything another
//! device wrote that refers to an original is seen before it is freed
//! (proofs/model/Photos/Devices.lean).
use crate::cache::{Disk, Memory, Recent};
use crate::{joined, marks};
use commonty_photos_core::index::{self, Entry};
use commonty_photos_core::kept::{self, Kind};
use commonty_photos_core::library::{self as core, Item, Keep, Library, View};
use commonty_photos_core::pack::{self, Size, Tiles};
use commonty_photos_core::recipe::Recipe;
use commonty_photos_core::facts::Facts;
use commonty_photos_core::{exif, fingerprint, live, mp4, raw, takeout};
pub use commonty_storage_media::{Blobs, CLOCK_DOUBT, GRACE};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};

pub mod beside;
pub mod collages;
mod here;
pub use here::Kept;

/// How stale a device's view of storage may be when it writes.
pub const LAG: i64 = 86_400;
/// How often the freeing pass runs on a device by itself (`weekly`).
pub const WEEK: i64 = 7 * 86_400;

/// The sessions of a `Blobs`' `put_source`, by a count of those given up:
/// a session given up part way leaves every file sent in it unstored, so
/// the next `sources_done` after one fails, and with it every upload
/// stored before it (`finish` marks each Failed), whichever session the
/// later ones went in.
#[derive(Debug, Default)]
pub struct Aborts {
    made: std::sync::atomic::AtomicU64,
    seen: std::sync::atomic::AtomicU64,
}

impl Aborts {
    /// A session given up, its files unstored.
    pub fn aborted(&self) {
        self.made.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// No session given up since the last call.
    pub fn clean(&self) -> bool {
        let now = self.made.load(std::sync::atomic::Ordering::SeqCst);
        self.seen.swap(now, std::sync::atomic::Ordering::SeqCst) == now
    }
}

/// A source too large to hold whole, opened again for each read of it.
pub trait ReadSeek: std::io::Read + std::io::Seek + Send {}
impl<T: std::io::Read + std::io::Seek + Send> ReadSeek for T {}
pub type Opener<'a> = &'a (dyn Fn() -> std::io::Result<Box<dyn ReadSeek>> + Sync);

pub struct Upload {
    pub name: String,
    pub bytes: Vec<u8>,
    pub from: Option<String>,
    pub modified: i64,
    // what an import's source kept for it, over what the file itself says
    pub given: Given,
}

/// An import's own record of a photo (Ente's, a Takeout sidecar's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Given {
    pub taken: Option<i64>,
    pub place: Option<(f64, f64)>,
    pub caption: Option<String>,
    pub favourite: bool,
    /// the entry's id, where the source gives the same one each time: brought
    /// in twice, or by two devices, it is one photo
    pub id: Option<[u8; 32]>,
    /// minutes from UTC where it was taken, where the file does not say it
    pub offset: Option<i16>,
    /// it begins hidden, or in Trash since then
    pub hidden: bool,
    pub trashed: Option<i64>,
    pub facts: Facts,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    Entry { id: [u8; 32], shared: bool },
    Failed(String),
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Packs {
    names: BTreeMap<String, Vec<String>>,
    at: BTreeMap<String, String>,
    // each pack's stamp when its table was read: a pack is read again only
    // when it changed
    #[serde(default)]
    stamps: BTreeMap<String, String>,
}

// What INDEX holds. The stamps are the account's own, so a reader knows which
// entries have changed since; anything else of this device stays out
#[derive(Serialize, Deserialize)]
struct Index { lib: Shared<Library>, packs: Packs, stamps: Shared<BTreeMap<String, String>> }

#[derive(Default, Serialize, Deserialize)]
struct Local {
    lib: Shared<Library>,
    packs: Shared<Packs>,
    // each entry object's stamp when last read
    stamps: Shared<BTreeMap<String, String>>,
    // when this device first saw each mark, by its own clock: GRACE is
    // waited on this clock too, so a device whose clock runs ahead frees
    // nothing early
    #[serde(default)]
    seen_marks: BTreeMap<String, i64>,
    // when the freeing pass last ran here
    #[serde(default)]
    last_weekly: i64,
    // what the version that wrote it knows of an entry (FORM). A version from
    // before this writes the record without it, and without every field of an
    // entry it does not know, the entries' stamps as they were
    #[serde(default)]
    form: u32,
}
// 2: an edit's tools. One more with each field an older version would leave
// out, and `Local::doubted` names the entries that may have had it
const FORM: u32 = 2;

/// One of the library's parts, handed out in a moment to be read or written
/// down while the library goes on: changed meanwhile, it is copied first.
#[derive(Default)]
struct Shared<T>(Arc<T>);
impl<T> Clone for Shared<T> { fn clone(&self) -> Self { Shared(self.0.clone()) } }
impl<T> std::ops::Deref for Shared<T> { type Target = T; fn deref(&self) -> &T { &self.0 } }
impl<T: Clone> std::ops::DerefMut for Shared<T> { fn deref_mut(&mut self) -> &mut T { Arc::make_mut(&mut self.0) } }
impl<T> Shared<T> { fn is(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) } }
impl<T: Serialize> Serialize for Shared<T> { fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { self.0.serialize(s) } }
impl<'d, T: Deserialize<'d>> Deserialize<'d> for Shared<T> { fn deserialize<D: serde::Deserializer<'d>>(d: D) -> Result<Self, D::Error> { T::deserialize(d).map(|v| Shared(Arc::new(v))) } }

// `Local`'s parts, each read alone: what else the record holds is passed over
#[derive(Deserialize)]
struct Items { lib: Shared<Library> }
#[derive(Deserialize)]
struct Tiled { packs: Shared<Packs> }
#[derive(Deserialize)]
struct Rest {
    stamps: Shared<BTreeMap<String, String>>,
    #[serde(default)]
    seen_marks: BTreeMap<String, i64>,
    #[serde(default)]
    last_weekly: i64,
    #[serde(default)]
    form: u32,
}

impl Local {
    // The entries a version that knows less may have written down without all
    // they hold: read anew at the next refresh, as those that changed are, and
    // until then no change of one is made from what is here alone
    // (`write_over`). Whether there may be any
    fn doubted(&mut self) -> bool {
        if self.form >= FORM { return false; }
        let of: Vec<String> = self.lib.items.values().filter(|i| i.edits.is_some()).map(|i| entry_name(&i.id)).collect();
        for name in of { self.stamps.remove(&name); }
        true
    }

    // The parts side by side: Photos opens on this, and with 20,000 photos
    // one after the other took 120 ms. None unless every part reads
    fn read(b: &[u8]) -> Option<Local> {
        std::thread::scope(|s| {
            let lib = s.spawn(|| serde_json::from_slice::<Items>(b).ok());
            let packs = s.spawn(|| serde_json::from_slice::<Tiled>(b).ok());
            let rest = serde_json::from_slice::<Rest>(b).ok();
            let (lib, packs, rest) = (lib.join().ok()??.lib, packs.join().ok()??.packs, rest?);
            Some(Local { lib, packs, stamps: rest.stamps, seen_marks: rest.seen_marks, last_weekly: rest.last_weekly, form: rest.form })
        })
    }
}

/// The library's record as it stands, to be written down (`keep`) with the
/// library let go: written whole, 20,000 photos take a tenth of a second.
pub struct Note { n: u64, local: Local, disk: Arc<Disk>, written: Arc<Written> }

// What is on this device's disk: the record as a whole, and the entries
// changed since, which are written alone and at once
#[derive(Default)]
struct Written { whole: Mutex<u64>, since: Mutex<BTreeMap<String, (u64, Since)>> }
// an entry, and the version of it in storage where that is known
#[derive(Serialize, Deserialize)]
struct Since {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stamp: Option<String>,
    #[serde(flatten)]
    item: Item,
}

impl Note {
    pub fn keep(self) -> Result<(), String> {
        let mut whole = self.written.whole.lock().unwrap_or_else(|e| e.into_inner());
        // a later one is there
        if self.n <= *whole { return Ok(()); }
        self.disk.put(STATE, &serde_json::to_vec(&self.local).map_err(|e| e.to_string())?)?;
        *whole = self.n;
        let mut since = self.written.since.lock().unwrap_or_else(|e| e.into_inner());
        if since.is_empty() { return Ok(()); }
        since.retain(|_, (n, _)| *n > self.n);
        put_since(&self.disk, &since)
    }
}
fn put_since(disk: &Disk, since: &BTreeMap<String, (u64, Since)>) -> Result<(), String> {
    disk.put(SINCE, &serde_json::to_vec(&since.values().map(|(_, i)| i).collect::<Vec<_>>()).map_err(|e| e.to_string())?)
}

/// The library as it was handed out (`Photos::look`), brought up to date from
/// storage with the library let go; `Photos::take` puts it in its place.
pub struct Look {
    was: (Shared<Library>, Shared<Packs>, Shared<BTreeMap<String, String>>),
    lib: Shared<Library>,
    packs: Shared<Packs>,
    stamps: Shared<BTreeMap<String, String>>,
    // packs that changed, with what they hold when it is not known whether
    // this device's copy is the same
    changed: Vec<(String, Option<Vec<[u8; 32]>>)>,
    unread: BTreeSet<String>,
}

/// The question an edit waits for: what is stored now, and every edit there
/// the person has not seen.
#[derive(Debug, PartialEq)]
pub struct Asked {
    pub there: Option<Recipe>,
    pub unseen: Vec<Recipe>,
}

#[derive(Serialize, Deserialize)]
struct Settings { trash_days: u32 }

/// The library's small records of this device alone (`Photos::local`).
pub struct Locals {
    disk: Arc<Disk>,
    // one change of a record that is read first at a time
    turn: Mutex<()>,
}

impl Locals {
    pub fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> { self.disk.kept(&format!("local/{name}")) }
    pub fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.disk.keep(&format!("local/{name}"), bytes) }
    /// Held while one is read and written back.
    pub fn turn(&self) -> std::sync::MutexGuard<'_, ()> { self.turn.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
}

// Cloned (its records copied, its caches shared) for every change: shared.rs
#[derive(Clone)]
pub struct Photos {
    disk: Arc<Disk>,
    // pictures viewed lately, within the person's cap (cache.rs, Recent)
    recent: Arc<Recent>,
    // one read from storage at a time for each picture or pack: a screen of
    // tiles asking at once fetches their pack once
    fetching: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
    // and which pack is read next (turns.rs)
    turns: Arc<crate::turns::Turns>,
    tiles: Arc<Memory>,
    screens: Arc<Memory>,
    // videos' opening seconds near the screen
    heads: Arc<Memory>,
    // which change this copy came of, and the last change that let each name
    // go: a read begun before one keeps nothing of what it let go
    pub(crate) turn: u64,
    gone: Arc<RwLock<HashMap<String, u64>>>,
    fp_key: [u8; 32],
    locals: Arc<Locals>,
    // what shows as one in the timeline (closed.rs)
    pub(crate) closed: crate::closed::Held,
    lib: Shared<Library>,
    packs: Shared<Packs>,
    stamps: Shared<BTreeMap<String, String>>,
    // counts what is written down (`Note`), over every copy: one of a change
    // that broke off is not used again
    notes: Arc<AtomicU64>,
    written: Arc<Written>,
    seen_marks: BTreeMap<String, i64>,
    last_weekly: i64,
    unread: BTreeSet<String>,
}

/// What a freeing pass did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Freed { pub left_trash: usize, pub originals: usize }

// JSON has no "not a number": an entry with such a place would not read again
fn on_earth(p: &core::Place) -> bool { p.lat.is_finite() && p.lon.is_finite() }

const STATE: &str = "photos/state";
// entries changed here since STATE was written
const SINCE: &str = "photos/state-since";
// so many of them, and the whole is written
const MOST_SINCE: usize = 100;
// the whole library as one device last read it, for a device that has none of it
pub(crate) const INDEX: &str = "photos/i/1";
// what a name left for the refresh's next portion answers (shared.rs)
pub(crate) const LATER: &str = "left for the next portion";
// fewer entries are read as fast one by one
const INDEX_FROM: usize = 50;
pub(crate) fn entry_name(id: &[u8; 32]) -> String { format!("photos/e/{}", hex::encode(id)) }
/// Where an album is kept, and where its details are (the app saves both
/// through core's saves)
pub const ALBUMS: &str = "photos/a/";
pub const DETAILS: &str = "photos/ad/";
fn album_name(id: &str) -> String { format!("{ALBUMS}{id}") }
pub(crate) fn original(content: &str) -> String { format!("photos/o/{content}") }
/// The file as it was added, from where `Photos::original_at` said.
pub fn read_original(b: &dyn Blobs, name: &str) -> Result<Vec<u8>, String> { kept::restore(&b.get(name)?, &CODECS) }
pub(crate) fn mark(content: &str) -> String { format!("photos/gone/{content}") }
pub fn screen_name(id: &[u8; 32]) -> String { format!("photos/s/{}", hex::encode(id)) }
pub(crate) fn half_name(id: &[u8; 32]) -> String { format!("photos/h/{}", hex::encode(id)) }

/// Files this large and up are read in parts, never held whole (`add_big`):
/// an import holds one file at a time, and never one this large.
pub const BIG: u64 = 48 << 20;
// what a video's date is read from (its index comes first), and its first
// frame made from
const OWN_DATE_HEAD: u64 = 512 << 10;
const FRAME_HEAD: u64 = 8 << 20;
/// What the recent cache keeps by default (Settings, Keep recently viewed).
pub const RECENT: u64 = 200 << 20;
// what memory keeps near the screen
const MOST_TILES: usize = 96 << 20;
const MOST_SCREENS: usize = 64 << 20;
const MOST_HEADS: usize = 32 << 20;
// what is read of a pack to know its pictures: its table, in most packs all of it
const PACK_HEAD: u64 = 64 << 10;
// what of a big file is looked at to tell what it is
const BIG_HEAD: u64 = 64 << 10;
// the largest TIFF drawn: one is held whole for it
const MOST_TIFF: u64 = 512 << 20;

// a video's opening seconds, on this device only: where its playable file
// starts in the kept form (8 bytes), then its first bytes
fn head_name(id: &[u8; 32]) -> String { format!("photos/vh/{}", hex::encode(id)) }

/// How much of a video plays from this device before the network is
/// needed: its index and about its first seconds, at full quality.
pub const OPENING_MS: u64 = 4000;
const MOST_HEAD: u64 = 32 << 20;
/// The most of a video one read returns; the player asks again for more.
pub const MOST_READ: u64 = 4 << 20;
pub fn head_len(total: u64, duration_ms: u64) -> u64 {
    let seconds = if duration_ms == 0 { MOST_HEAD } else { u64::try_from(u128::from(total) * u128::from(OPENING_MS) / u128::from(duration_ms)).unwrap_or(u64::MAX) };
    seconds.saturating_add(512 << 10).clamp(1 << 20, MOST_HEAD).min(total)
}
// "photos/p/<size>/<month>-<n>": the month a pack holds
fn pack_month(name: &str) -> Option<u32> { name.rsplit('/').next()?.split_once('-')?.0.parse().ok() }
fn at_key(size: Size, id: &[u8; 32]) -> String { format!("{}/{}", size.name(), hex::encode(id)) }
pub(crate) fn month_of(i: &Item) -> u32 { core::entry(i).month() }
/// The threads an upload's work (renditions, the lossless JPEG form) runs
/// on: a quarter of the machine, so an import never takes it from the
/// window.
pub fn import_pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(1, |n| n.get() / 4).max(1);
        rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(|i| format!("photos-import-{i}")).build()
            .unwrap_or_else(|_| rayon::ThreadPoolBuilder::new().num_threads(1).build().expect("one thread"))
    })
}
pub(crate) const CODECS: [&dyn kept::Codec; 2] = [&commonty_photos_codecs::lepton::Lepton, &mp4::Faststart];

/// An upload's work, done with no library held (`make`, `make_big`): its
/// fingerprint, kept form, renditions and details. A big file's bytes are
/// read again from its source when stored.
pub struct Made<'a> {
    up: Upload,
    // the original, while dedup may compare it (`place`); none for a big file
    original: Option<Vec<u8>>,
    len: u64,
    fp: [u8; 32],
    kind: Kind,
    body: Body<'a>,
    renditions: Option<commonty_photos_render::Renditions>,
    details: exif::Details,
    duration_ms: u32,
    // a video's own record of when it was made (its mvhd)
    created: Option<i64>,
    // what a picture and the film of its moment have in common
    moment: live::Moment,
}

enum Body<'a> {
    Kept(Vec<u8>),
    // the kept form's header (and a streamed video's 8 bytes), then the
    // source read again in the plan's order; the hash of the source's bytes
    // as they go, the moved index left out
    Streamed { open: Opener<'a>, head: Vec<u8>, plan: Option<mp4::Streamed>, rest: [u8; 32] },
}

impl Made<'_> {
    /// The file's name, as the import gave it.
    pub fn name(&self) -> &str { &self.up.name }
    /// The entry's id, where its source gives one
    pub fn id(&self) -> Option<[u8; 32]> { self.up.given.id }
    /// Stored as a new copy, compared with none already there: a comparison
    /// reads those, which may be on the boxes only
    pub fn compared_with_none(&mut self) { self.original = None; }
    /// Its pictures, for a file that none could be made of (trimmed.rs).
    pub(crate) fn pictured(&mut self, r: commonty_photos_render::Renditions) { self.renditions = Some(r); }
    /// The original's hash, as its kept form records it: what an import
    /// checks its source against when it goes on later.
    pub fn hash(&self) -> [u8; 32] {
        let head = match &self.body { Body::Kept(k) => &k[..], Body::Streamed { head, .. } => &head[..] };
        head.get(13..45).and_then(|h| h.try_into().ok()).unwrap_or([0; 32])
    }
}

/// A raw entry's preview as read from storage (`Photos::raw_picture`).
pub struct RawPicture {
    pub jpeg: Vec<u8>,
    pub details: exif::Details,
    pub kind: Kind,
}

fn is_raw_kind(kind: &str) -> bool { matches!(kind, "rawtiff" | "cr3" | "raf") }

// the names camera raw files have, for entries an earlier version did not
// know were raw
const RAW_NAMES: [&str; 18] = ["nef", "nrw", "cr2", "cr3", "crw", "arw", "srf", "sr2", "dng", "orf", "rw2", "rwl", "pef", "raf", "srw", "3fr", "erf", "iiq"];
fn raw_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| RAW_NAMES.iter().any(|r| ext.eq_ignore_ascii_case(r)))
}

/// Where a made upload's original goes (`Photos::place`), and its entry's id.
pub struct Placed {
    pub content: String,
    pub shared: bool,
    pub id: [u8; 32],
}

/// A made upload stored: what its entry needs, and its grid tiles.
pub struct Ready {
    pub(crate) name: String,
    pub(crate) shared: bool,
    pub(crate) item: Item,
    pub(crate) grid: Option<(Vec<u8>, Vec<u8>)>,
}

impl Ready {
    /// The file's name, as the import gave it.
    pub fn name(&self) -> &str { &self.name }
    /// Whether `m` may hold the same bytes (its fingerprint and length):
    /// then this one must be in the library before `m` is placed.
    pub fn may_match(&self, m: &Made) -> bool { self.item.fp == m.fp && self.item.bytes == m.len }
}

/// An upload's work: what is made of its bytes, which are let go once
/// `place` has compared them.
pub fn make(fp_key: &[u8; 32], mut up: Upload) -> Made<'static> {
    let bytes = std::mem::take(&mut up.bytes);
    let kind = kept::sniff(&bytes);
    let kept = match kind {
        Kind::Jpeg => kept::keep(&bytes, &[&commonty_photos_codecs::lepton::Lepton]),
        Kind::Video => kept::keep_streamable(&bytes, &mp4::Faststart),
        _ => kept::keep(&bytes, &[]),
    };
    let duration_ms = if kind == Kind::Video { mp4::duration_ms(&bytes).and_then(|d| u32::try_from(d).ok()).unwrap_or(0) } else { 0 };
    let created = if kind == Kind::Video { mp4::created(&bytes) } else { None };
    Made {
        moment: live::moment(&bytes, kind == Kind::Video),
        fp: fingerprint::of(fp_key, &bytes), renditions: commonty_photos_render::make(&bytes).ok(), details: exif::read(&bytes),
        len: bytes.len() as u64, kind, body: Body::Kept(kept), duration_ms, created, original: Some(bytes), up,
    }
}

// a reader whose bytes, as they go, are hashed: at its end, a source that
// changed since it was first read is an error, so nothing half is stored
struct Watched<R> { r: R, hash: Arc<Mutex<blake3::Hasher>> }
impl<R: std::io::Read> std::io::Read for Watched<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.r.read(buf)?;
        self.hash.lock().unwrap_or_else(|e| e.into_inner()).update(&buf[..n]);
        Ok(n)
    }
}
struct Checked<R> { r: R, hash: Arc<Mutex<blake3::Hasher>>, want: [u8; 32] }
impl<R: std::io::Read> std::io::Read for Checked<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.r.read(buf)?;
        if n == 0 && !buf.is_empty() && *self.hash.lock().unwrap_or_else(|e| e.into_inner()).finalize().as_bytes() != self.want {
            return Err(std::io::Error::other("the file changed while it was imported"));
        }
        Ok(n)
    }
}

/// The same for a file too large to hold (BIG and up), read once here for
/// its fingerprint, hash and kind; a video's index is planned to move first
/// (`mp4::streamed`).
pub fn make_big<'a>(fp_key: &[u8; 32], open: Opener<'a>, up: Upload) -> Result<Made<'a>, String> {
    use std::io::{Read, Seek};
    let io = |e: std::io::Error| format!("{}: {e}", up.name);
    let len = { let mut r = open().map_err(io)?; r.seek(std::io::SeekFrom::End(0)).map_err(io)? };
    let mut first = vec![0u8; BIG_HEAD.min(len) as usize];
    open().map_err(io)?.read_exact(&mut first).map_err(io)?;
    let kind = kept::sniff(&first);
    // a raw file's previews and details, from its first bytes; its largest
    // preview read alone, never the file
    let (renditions, details) = if raw::is_raw(kind) {
        let mut head = vec![0u8; (raw::HEAD as u64).min(len) as usize];
        open().map_err(io)?.read_exact(&mut head).map_err(io)?;
        let preview = raw::previews(&head, len).into_iter().take(3).find_map(|s| {
            let mut r = open().ok()?;
            r.seek(std::io::SeekFrom::Start(s.at)).ok()?;
            let mut j = vec![0u8; usize::try_from(s.len).ok()?];
            r.read_exact(&mut j).ok()?;
            raw::drawable(&j).then_some(j)
        });
        let d = raw::details(&head, preview.as_deref());
        let r = preview.and_then(|p| commonty_photos_render::picture(&p, d.orientation.unwrap_or(1)).ok());
        (r, d)
    } else if kind == Kind::Tiff && len <= MOST_TIFF {
        // a TIFF is large as a rule (16 bits a colour, hardly packed), so one
        // is read whole for its pictures
        let mut all = Vec::new();
        open().map_err(io)?.take(len).read_to_end(&mut all).map_err(io)?;
        (commonty_photos_render::make(&all).ok(), exif::read(&all))
    } else {
        (None, exif::read(&first))
    };
    let plan = if kind == Kind::Video { mp4::streamed(&mut open().map_err(io)?, len) } else { None };
    // the index's place, left out of `rest` (it is sent moved)
    let skip = plan.as_ref().map_or(len..len, |p| p.ms..p.ms + p.ml);
    let (mut fp, mut hash, mut rest, mut moov, mut at) = (fingerprint::Hasher::new(fp_key), blake3::Hasher::new(), blake3::Hasher::new(), blake3::Hasher::new(), 0u64);
    let mut r = open().map_err(io)?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = r.read(&mut buf).map_err(io)?;
        if n == 0 { break; }
        let part = &buf[..n];
        fp.update(part);
        hash.update(part);
        let (a, b) = (at, at + n as u64);
        let cut = |x: u64| (x.clamp(a, b) - a) as usize;
        rest.update(&part[..cut(skip.start)]);
        moov.update(&part[cut(skip.start)..cut(skip.end)]);
        rest.update(&part[cut(skip.end)..]);
        at = b;
    }
    if at != len { return Err(format!("{}: the file changed while it was read", up.name)); }
    let hash = *hash.finalize().as_bytes();
    let head = match &plan {
        Some(p) => {
            // the index read for the plan is the one hashed here
            let mut back = p.moov.clone();
            let ok = mp4::unshift(&mut back, p.ml) && blake3::hash(&back) == moov.finalize();
            if !ok { return Err(format!("{}: the file changed while it was read", up.name)); }
            [&kept::streamed_head(mp4::ID, len, &hash)[..], &p.ms.to_be_bytes()].concat()
        }
        None => kept::stored_head(len, &hash),
    };
    let duration_ms = plan.as_ref().and_then(|p| p.duration_ms).and_then(|d| u32::try_from(d).ok()).unwrap_or(0);
    // its index moved (the plan's), or at its start already (the first bytes)
    let created = if kind == Kind::Video { plan.as_ref().and_then(|p| mp4::moov_created(&p.moov)).or_else(|| mp4::created_head(&first)) } else { None };
    Ok(Made {
        // no moving half is this large
        moment: if kind == Kind::Video { Default::default() } else { live::moment(&first, false) },
        fp: fp.finish(), renditions, details, len, kind, duration_ms, created, original: None,
        body: Body::Streamed { open, head, plan, rest: *rest.finalize().as_bytes() }, up,
    })
}

/// A placed upload's original (when it is a new copy) and screen pictures
/// sent, with no library held; what its entry needs comes back.
pub fn store(b: &dyn Blobs, m: Made, p: Placed) -> Result<Ready, String> {
    use std::io::{Cursor, Read, Seek, SeekFrom};
    let name = m.up.name.clone();
    let fail = |e: String| format!("{name}: {e}");
    if !p.shared {
        match &m.body {
            Body::Kept(k) => b.put_source(&original(&p.content), &mut Cursor::new(k), k.len() as u64).map_err(fail)?,
            Body::Streamed { open, head, plan, rest } => {
                let io = |e: std::io::Error| fail(e.to_string());
                let watch = Arc::new(Mutex::new(blake3::Hasher::new()));
                let at = |from: u64, n: u64| -> std::io::Result<Watched<std::io::Take<Box<dyn ReadSeek>>>> {
                    let mut r = open()?;
                    r.seek(SeekFrom::Start(from))?;
                    Ok(Watched { r: r.take(n), hash: watch.clone() })
                };
                let len = m.len;
                let body: Box<dyn Read> = match plan {
                    None => Box::new(Cursor::new(head.clone()).chain(at(0, len).map_err(io)?)),
                    Some(s) => Box::new(Cursor::new(head.clone()).chain(at(0, s.ds).map_err(io)?).chain(Cursor::new(s.moov.clone()))
                        .chain(at(s.ds, s.ms - s.ds).map_err(io)?).chain(at(s.ms + s.ml, len - (s.ms + s.ml)).map_err(io)?)),
                };
                let mut checked = Checked { r: body, hash: watch.clone(), want: *rest };
                b.put_source(&original(&p.content), &mut checked, head.len() as u64 + len).map_err(fail)?;
            }
        }
    }
    if let Some(r) = &m.renditions {
        b.put_source(&screen_name(&p.id), &mut Cursor::new(&r.screen), r.screen.len() as u64).map_err(fail)?;
        b.put_source(&half_name(&p.id), &mut Cursor::new(&r.half), r.half.len() as u64).map_err(fail)?;
    }
    let (up, d) = (&m.up, &m.details);
    let (width, height) = m.renditions.as_ref().map(|r| (r.width, r.height)).unwrap_or((d.width.unwrap_or(0), d.height.unwrap_or(0)));
    let given = &up.given;
    let offset = d.offset_minutes.or(given.offset).or_else(|| takeout::zone(given.taken?, d)).unwrap_or(0);
    let mut item = Item {
        id: p.id, fp: m.fp, content: p.content, taken: up.given.taken.or(d.taken).or(m.created).unwrap_or(up.modified), offset_minutes: offset,
        bytes: m.len, width, height, media: match m.kind { Kind::Video => 1, k if raw::is_raw(k) => 2, Kind::Gif => 3, _ => 0 }, duration_ms: m.duration_ms,
        name: up.name.clone(), kind: format!("{:?}", m.kind).to_lowercase(), camera: d.camera.clone(),
        place: match (up.given.place, d.lat, d.lon) {
            (Some((lat, lon)), _, _) | (None, Some(lat), Some(lon)) => Some(core::Place { lat, lon }),
            _ => None,
        },
        caption: up.given.caption.clone(), screenshot: up.name.to_lowercase().contains("screenshot"), favourite: given.favourite, hidden: given.hidden, trashed: given.trashed, edits: None,
        from: up.from.clone(), changed: 0,
        // read from the file itself by this version (videos, HEIC)
        dated: true,
        other: Default::default(),
    };
    // a video longer than any moving half is one of its own
    let with = given.facts.with.filter(|_| item.may_move());
    let dates = commonty_photos_core::dates::Dates { file_only: given.taken.or(d.taken).or(m.created).is_none(), ..given.facts.dates.clone() };
    item.set_facts(&Facts { with, dates, ..given.facts.clone() });
    item.set_moment(&m.moment);
    Ok(Ready { name, shared: p.shared, item, grid: m.renditions.map(|r| (r.grid, r.grid2x)) })
}

fn lacks(stamps: &BTreeMap<String, String>, b: &dyn Blobs) -> Result<usize, String> {
    Ok(b.list("photos/e/")?.iter().filter(|(n, s)| stamps.get(n) != Some(s)).count())
}

impl Look {
    // what INDEX holds as it stands in storage now, where this device is behind
    // false when there is one and it did not come
    fn take_index(&mut self, b: &dyn Blobs) -> bool {
        let i: Index = match b.list(INDEX).map(|l| !l.is_empty()) {
            Ok(true) => match read_json(b, INDEX) {
                Ok(i) => i,
                Err(e) => { eprintln!("photos: the library's index not read: {e}"); return false; }
            },
            _ => return true,
        };
        for (name, stamp) in b.list("photos/e/").unwrap_or_default() {
            if self.stamps.get(&name) == Some(&stamp) || i.stamps.get(&name) != Some(&stamp) { continue; }
            let id: String = name.trim_start_matches("photos/e/").chars().take(64).collect();
            if let Some(item) = i.lib.items.get(&id) {
                self.lib.take(item.clone());
                self.stamps.insert(name, stamp);
            }
        }
        for (at, name) in i.packs.at {
            if !self.packs.stamps.contains_key(&name) { self.packs.at.insert(at, name); }
        }
        for (name, stamp) in i.packs.stamps { self.packs.stamps.entry(name).or_insert(stamp); }
        true
    }

    /// Storage as it is now.
    pub fn read(mut self, b: &dyn Blobs) -> Result<Look, String> {
        // much of it not here: from one file, then only what changed since
        // (each entry is a file of its own, asked of a box one by one)
        let behind = lacks(&self.stamps, b)? >= INDEX_FROM;
        let index = !behind || self.take_index(b);
        let mut read = 0;
        let mut unread = BTreeSet::new();
        let mut failed = 0;
        let listed = Photos::folded(b, "photos/e/", joined::entry)?;
        let mut by_id: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for (name, stamp) in &listed {
            // a name is "photos/e/<id>", or a conflict copy of it
            let id = name.trim_start_matches("photos/e/").chars().take(64).collect::<String>();
            by_id.entry(id).or_default().push((name.clone(), stamp.clone()));
        }
        let mut seen = BTreeSet::new();
        for (id, copies) in by_id {
            seen.insert(id.clone());
            if copies.iter().all(|(n, s)| self.stamps.get(n) == Some(s)) { continue; }
            let mut best: Option<(Item, &String)> = None;
            for (name, stamp) in &copies {
                let item: Item = match read_json(b, name) {
                    Ok(item) => item,
                    Err(e) if e == LATER => { unread.insert(name.clone()); continue; }
                    Err(e) => {
                        // neither the index nor the first few: the boxes are
                        // out of reach, and so are the thousand after them
                        if !index && read == 0 && failed >= 2 { return Err(format!("not read yet: {e}")); }
                        eprintln!("photos: {name} not read: {e}");
                        failed += 1;
                        unread.insert(name.clone());
                        continue;
                    }
                };
                read += 1;
                if best.as_ref().is_none_or(|(old, _)| item.changed > old.changed) { best = Some((item, stamp)); }
                self.stamps.insert(name.clone(), stamp.clone());
            }
            if let Some((item, stamp)) = best {
                // a change is made on the version that is shown, which can be
                // a copy that could not be joined yet
                self.stamps.insert(entry_name(&item.id), stamp.clone());
                self.lib.take(item);
            }
        }
        // entries gone from storage (emptied from Trash on another device)
        let gone: Vec<[u8; 32]> = self.lib.items.values().filter(|i| !seen.contains(&hex::encode(i.id))).map(|i| i.id).collect();
        for id in gone { self.lib.drop_entry(&id); }
        let listed_albums = Photos::folded(b, ALBUMS, joined::album)?;
        // brought to this device, where the editor and a save look for them
        let listed_marks = Photos::folded(b, marks::FOLDER, marks::join)?;
        // written to only when a name went: it is copied then
        let all: Vec<(String, String)> = listed.iter().chain(&listed_albums).chain(&listed_marks).cloned().collect();
        let names: BTreeSet<&String> = all.iter().map(|(n, _)| n).collect();
        if self.stamps.keys().any(|n| !names.contains(n)) { only_listed(&mut self.stamps, &all); }
        for (name, stamp) in listed_marks {
            if self.stamps.get(&name) != Some(&stamp) && b.get(&name).is_ok() { self.stamps.insert(name, stamp); }
        }
        let mut albums = BTreeMap::new();
        for (name, stamp) in listed_albums {
            let id = name.trim_start_matches(ALBUMS).to_string();
            if self.stamps.get(&name) == Some(&stamp) {
                if let Some(a) = self.lib.albums.get(&id) { albums.insert(id, a.clone()); continue; }
            }
            match read_json::<core::Album>(b, &name) {
                Ok(a) => { self.stamps.insert(name, stamp); albums.insert(id, a); }
                Err(e) => {
                    eprintln!("photos: {name} not read: {e}");
                    unread.insert(name);
                    if let Some(a) = self.lib.albums.get(&id) { albums.insert(id, a.clone()); }
                }
            }
        }
        if self.lib.albums != albums { self.lib.albums = albums; }
        let mut details = BTreeMap::new();
        for (name, _) in Photos::folded(b, DETAILS, joined::details)? {
            let id = name.trim_start_matches(DETAILS).to_string();
            match read_json::<core::Details>(b, &name) {
                Ok(d) => { details.insert(id, d); }
                Err(e) => {
                    eprintln!("photos: {name} not read: {e}");
                    unread.insert(name);
                    if let Some(d) = self.lib.details.get(&id) { details.insert(id, d.clone()); }
                }
            }
        }
        if self.lib.details != details { self.lib.details = details; }
        if let Ok(bytes) = b.get("photos/settings") {
            if let Ok(s) = serde_json::from_slice::<Settings>(&bytes) { if self.lib.trash_days != s.trash_days { self.lib.trash_days = s.trash_days; } }
        }
        // which pictures each pack holds, from its table alone: a pack's
        // pictures are read when they are looked at (photos.md, Browsing)
        let mut listed = Photos::folded(b, "photos/p/", joined::pack)?;
        // (the index says what a pack holds; which packs a month has is made here)
        if !behind && listed.len() == self.packs.stamps.len() && listed.iter().all(|(n, s)| self.packs.stamps.get(n) == Some(s)) {
            self.unread = unread;
            return Ok(self);
        }
        let mut packs = Packs::default();
        listed.sort_by_key(|(n, _)| { let (head, num) = n.rsplit_once('-').unwrap_or((n, "0")); (head.to_string(), num.parse::<u64>().unwrap_or(0)) });
        let mut held: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (at, name) in &self.packs.at { held.entry(name.as_str()).or_default().push(at.as_str()); }
        for (name, stamp) in &listed {
            let rest = name.trim_start_matches("photos/p/");
            let Some((size, file)) = rest.split_once('/') else { continue };
            let Some((month, _)) = file.rsplit_once('-') else { continue };
            packs.names.entry(format!("{size}/{month}")).or_default().push(name.clone());
            if self.packs.stamps.get(name) == Some(stamp) {
                for at in held.get(name.as_str()).into_iter().flatten() { packs.at.insert(at.to_string(), name.clone()); }
            } else {
                let ids = match Photos::pack_ids(b, name) {
                    Ok(ids) => ids,
                    Err(e) => {
                        if e != LATER { eprintln!("photos: {name} not read: {e}"); }
                        unread.insert(name.clone());
                        for at in held.get(name.as_str()).into_iter().flatten() { packs.at.insert(at.to_string(), name.clone()); }
                        continue;
                    }
                };
                self.changed.push((name.clone(), self.packs.stamps.is_empty().then(|| ids.clone())));
                for id in ids { packs.at.insert(format!("{size}/{}", hex::encode(id)), name.clone()); }
            }
            packs.stamps.insert(name.clone(), stamp.clone());
        }
        self.packs = Shared(Arc::new(packs));
        self.unread = unread;
        Ok(self)
    }
}

impl Photos {
    pub fn open(dir: &Path, key: [u8; 32], fp_key: [u8; 32]) -> Result<Photos, String> { Photos::open_with(dir, key, fp_key, RECENT) }

    /// Opened with the recent cache's cap, in bytes (0 keeps none).
    pub fn open_with(dir: &Path, key: [u8; 32], fp_key: [u8; 32], recent: u64) -> Result<Photos, String> {
        let disk = Arc::new(Disk::new(dir, key)?);
        let mut local = disk.get(STATE).and_then(|b| Local::read(&b)).unwrap_or_default();
        let doubted = local.doubted();
        // noted still until the whole is written
        let written = Arc::new(Written::default());
        for i in disk.get(SINCE).and_then(|b| serde_json::from_slice::<Vec<Since>>(&b).ok()).unwrap_or_default() {
            // (no version that knows less writes these: of the same change, this is the whole one)
            if local.lib.get(&i.item.id).is_none_or(|have| i.item.changed < have.changed || (i.item.changed == have.changed && !doubted)) { continue; }
            match &i.stamp {
                Some(s) => { local.stamps.insert(entry_name(&i.item.id), s.clone()); }
                None => { local.stamps.remove(&entry_name(&i.item.id)); }
            }
            local.lib.take(i.item.clone());
            written.since.lock().unwrap_or_else(|e| e.into_inner()).insert(hex::encode(i.item.id), (0, i));
        }
        Ok(Photos { recent: Arc::new(Recent::new(dir, key, recent, crate::cache::PHOTOS)?), fetching: Arc::default(), turns: Arc::default(), tiles: Arc::new(Memory::new(MOST_TILES)), screens: Arc::new(Memory::new(MOST_SCREENS)), heads: Arc::new(Memory::new(MOST_HEADS)), turn: 0, gone: Arc::default(), fp_key, locals: Arc::new(Locals { disk: disk.clone(), turn: Mutex::new(()) }), closed: Arc::default(), lib: local.lib, packs: local.packs, stamps: local.stamps, notes: Arc::default(), written, seen_marks: local.seen_marks, last_weekly: local.last_weekly, unread: BTreeSet::new(), disk })
    }

    /// The recent cache's cap changed (Settings): what is past it goes now.
    pub fn set_recent(&self, bytes: u64) { self.recent.set_cap(bytes); }
    /// This version opened the library and answered: what an older one
    /// kept here may now go, within the cap (cache.rs, Recent).
    pub fn settle(&self) { self.recent.settle(); }
    pub fn settled(&self) -> bool { self.recent.settled() }
    /// Who says a picture's other copy is on the boxes: only then does this
    /// device's copy go.
    pub fn set_safe(&self, safe: crate::cache::Safe) { self.recent.set_safe(safe); }
    /// What the recent cache holds on disk now, in bytes.
    pub fn recent_bytes(&self) -> u64 { self.recent.bytes() }

    /// Every file a read kept on the disk now (they are written behind it).
    pub fn flush_kept(&self) { self.recent.flush() }

    /// A shared album's picture this device viewed lately, by its own name
    /// under "photos/sa/" (photos_albums in the app): kept within the cap.
    pub fn recent_get(&self, name: &str) -> Option<Vec<u8>> {
        if !name.starts_with("photos/sa/") { return None; }
        self.recent.get(name)
    }
    pub fn recent_put(&self, name: &str, bytes: &[u8]) {
        if name.starts_with("photos/sa/") { self.recent.put(name, bytes); }
    }

    /// The account's fingerprint key: what an upload's work needs (`make`).
    pub fn fp_key(&self) -> [u8; 32] { self.fp_key }

    pub(crate) fn take_entry(&mut self, i: Item) { self.lib.take(i); }
    pub(crate) fn let_go(&self, name: &str) {
        self.gone.write().unwrap_or_else(|e| e.into_inner()).insert(name.into(), self.turn);
        self.recent.forget(name);
        for m in [&self.tiles, &self.screens, &self.heads] { m.forget(name); }
    }

    // `keep` runs unless a later change let `name` go
    fn keeping(&self, name: &str, keep: impl FnOnce()) {
        let gone = self.gone.read().unwrap_or_else(|e| e.into_inner());
        if gone.get(name).is_none_or(|t| *t <= self.turn) { keep(); }
    }

    // one fetch of `name` at a time: the others wait for it, then find it held
    fn one_fetch(&self, name: &str) -> Arc<Mutex<()>> {
        let mut f = self.fetching.lock().unwrap_or_else(|e| e.into_inner());
        if f.len() > 256 { f.retain(|_, m| Arc::strong_count(m) > 1); }
        f.entry(name.to_string()).or_default().clone()
    }

    fn save(&mut self) -> Result<(), String> { self.note().keep() }

    /// The record as it is now, for `Note::keep`.
    pub fn note(&mut self) -> Note {
        let local = Local { lib: self.lib.clone(), packs: self.packs.clone(), stamps: self.stamps.clone(), seen_marks: self.seen_marks.clone(), last_weekly: self.last_weekly, form: FORM };
        Note { n: self.notes.fetch_add(1, Relaxed) + 1, local, disk: self.disk.clone(), written: self.written.clone() }
    }

    // one entry changed: it alone is written down, at once (a photo just
    // hidden is hidden after a sudden stop too), not the whole record
    fn save_entry(&mut self, id: &[u8; 32]) -> Result<(), String> {
        let Some(item) = self.lib.get(id).cloned() else { return self.save() };
        let n = self.notes.fetch_add(1, Relaxed) + 1;
        let many = {
            let mut since = self.written.since.lock().unwrap_or_else(|e| e.into_inner());
            since.insert(hex::encode(id), (n, Since { stamp: self.stamps.get(&entry_name(id)).cloned(), item }));
            if since.len() <= MOST_SINCE { put_since(&self.disk, &since)?; }
            since.len() > MOST_SINCE
        };
        if many { self.save() } else { Ok(()) }
    }

    pub fn library(&self) -> &Library { &self.lib }

    /// Entries, albums and packs the last refresh could not read
    pub fn unread(&self) -> usize { self.unread.len() }
    /// Whether any of the library was ever read on this device.
    pub fn was_read(&self) -> bool { !self.stamps.is_empty() }

    /// This device's own small records (its backup's folders and what it has
    /// sent), sealed on its disk with the rest, never in storage.
    pub fn local(&self, name: &str) -> Result<Option<Vec<u8>>, String> { self.locals.get(name) }
    pub fn put_local(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.locals.put(name, bytes) }
    /// Those records alone: read and written also while the library is held,
    /// as a save on its way holds it.
    pub fn locals(&self) -> Arc<Locals> { self.locals.clone() }
    /// Held while one of them is read and written back, so that no other
    /// change of it comes between.
    pub fn local_turn(&self) -> std::sync::MutexGuard<'_, ()> { self.locals.turn() }

    /// How many entries changed in storage since this device read them
    pub fn lacks(&self, b: &dyn Blobs) -> Result<usize, String> {
        lacks(&self.stamps, b)
    }

    /// Keep INDEX near the library: written by a device that has read it whole,
    /// when there is none, when it is a tenth behind, or when an entry is gone
    /// for good: nothing of it stays in there
    pub fn keep_index(&self, b: &dyn Blobs) -> Result<(), String> {
        let n = self.stamps.len();
        if !self.unread.is_empty() || n < INDEX_FROM { return Ok(()); }
        let now = b.list(INDEX)?.into_iter().next().map(|(_, s)| s);
        let short = |n: &String| n.trim_start_matches("photos/e/").chars().take(12).collect::<String>();
        let here: BTreeSet<String> = self.stamps.keys().map(short).collect();
        let seen: Option<(String, BTreeSet<String>)> = self.local("index")?.and_then(|r| serde_json::from_slice(&r).ok());
        let near = match (&now, &seen) {
            (None, _) => false,
            (Some(s), Some((was, had))) if s == was => had.is_subset(&here) && (here.len() - had.len()) * 10 <= n,
            // another device wrote it since
            _ => true,
        };
        if !near {
            let mut packs = Packs::clone(&self.packs);
            packs.at.retain(|at, _| at.rsplit('/').next().is_some_and(|id| self.lib.items.contains_key(id)));
            let i = Index { lib: self.lib.clone(), packs, stamps: self.stamps.clone() };
            b.put(INDEX, &serde_json::to_vec(&i).map_err(|e| e.to_string())?)?;
        } else if seen.is_some_and(|(was, _)| Some(was) == now) { return Ok(()); }
        match b.list(INDEX)?.into_iter().next() {
            Some((_, s)) => self.put_local("index", &serde_json::to_vec(&(s, here)).map_err(|e| e.to_string())?),
            None => Ok(()),
        }
    }

    pub(crate) fn writable(b: &dyn Blobs) -> Result<(), String> {
        match b.age() {
            Some(a) if a <= LAG => Ok(()),
            _ => Err("Photos is catching up with your other devices; try again in a moment".into()),
        }
    }

    /// Take the account's library from storage: entries changed since this
    /// device last looked (conflicting copies joined), albums, and every
    /// grid pack this device lacks. One that does not come, or does not
    /// read, stops nothing else: it stays as last seen, is counted in
    /// `unread`, and is tried again at the next refresh.
    pub fn refresh(&mut self, b: &dyn Blobs) -> Result<(), String> {
        let look = self.look().read(b)?;
        if self.take(look).unwrap_or(false) { self.save()?; }
        Ok(())
    }

    /// The same with the library let go while storage is read: `look`, then
    /// `Look::read` holding nothing, then `take`.
    pub fn look(&self) -> Look {
        let was = (self.lib.clone(), self.packs.clone(), self.stamps.clone());
        Look { lib: was.0.clone(), packs: was.1.clone(), stamps: was.2.clone(), was, changed: Vec::new(), unread: BTreeSet::new() }
    }

    /// Whether anything was new; none when the library changed since `look`,
    /// and nothing is taken: look again.
    pub fn take(&mut self, l: Look) -> Option<bool> {
        if !(self.lib.is(&l.was.0) && self.packs.is(&l.was.1) && self.stamps.is(&l.was.2)) { return None; }
        let new = !(l.lib.is(&l.was.0) && l.packs.is(&l.was.1) && l.stamps.is(&l.was.2));
        for (name, ids) in &l.changed {
            // an older version kept no stamps: its copy is kept when it
            // holds the same pictures, else it is old
            let same = ids.as_ref().is_some_and(|ids| self.recent.get(name).is_some_and(|have| pack::table(&have).is_ok_and(|t| t.iter().map(|(i, _)| *i).eq(ids.iter().copied()))));
            if !same {
                self.let_go(name);
            }
        }
        (self.lib, self.packs, self.stamps, self.unread) = (l.lib, l.packs, l.stamps, l.unread);
        Some(new)
    }

    // the entries and packs to read for this device to have the library, once
    // it has what INDEX holds
    pub(crate) fn wanted(&self, b: &dyn Blobs) -> Result<Vec<String>, String> {
        let mut with = self.look();
        if self.lacks(b)? >= INDEX_FROM { with.take_index(b); }
        let mut names: Vec<String> = b.list("photos/e/")?.into_iter().filter(|(n, s)| with.stamps.get(n) != Some(s)).map(|(n, _)| n).collect();
        names.extend(b.list("photos/p/")?.into_iter().filter(|(n, s)| with.packs.stamps.get(n) != Some(s)).map(|(n, _)| n));
        Ok(names)
    }

    // the entry ids a pack holds, read from its table
    pub(crate) fn pack_ids(b: &dyn Blobs, name: &str) -> Result<Vec<[u8; 32]>, String> {
        let mut head = b.get_range(name, 0, PACK_HEAD)?;
        let need = pack::table_len(&head)?;
        if head.len() < need { head = b.get_range(name, 0, need as u64)?; }
        pack::ids(&head)
    }

    // the names under `prefix`, what two devices wrote apart joined first. A
    // copy that cannot be joined now stays beside the other
    fn folded(b: &dyn Blobs, prefix: &str, join: commonty_storage::merged::Join) -> Result<Vec<(String, String)>, String> {
        let listed = b.list(prefix)?;
        let copies: BTreeSet<&str> = listed.iter().filter_map(|(n, _)| n.split_once(" (conflict from ").map(|p| p.0)).collect();
        if copies.is_empty() { return Ok(listed); }
        for name in copies {
            if let Err(e) = b.update(name, join, &mut |_| Ok(None)) { eprintln!("photos: {name} left as it is: {e}"); }
        }
        b.list(prefix)
    }

    // an entry is written only while its original is not marked to be
    // freed (and is there): never lean on bytes that may be going
    pub(crate) fn original_kept(b: &dyn Blobs, content: &str) -> Result<(), String> {
        let kept_name = original(content);
        let there = |name: &str| b.list(name).map(|l| l.iter().any(|(n, _)| n == name));
        if there(&mark(content))? || !there(&kept_name)? {
            return Err("this photo's original is no longer kept".into());
        }
        Ok(())
    }

    // `mine`, made from `before`, over what is stored now, which another
    // device may have changed since. The stored one as it then is
    fn write_over<T: Serialize + serde::de::DeserializeOwned>(&mut self, b: &dyn Blobs, name: &str, join: commonty_storage::merged::Join, before: &T, mine: &T) -> Result<T, String> {
        let json = |v: &T| serde_json::to_vec(v).map_err(|e| e.to_string());
        let (before, mine) = (json(before)?, json(mine)?);
        let seen = self.stamps.get(name).cloned();
        let (stamp, bytes) = match b.change(name, join, seen.as_deref(), &before, &mine) {
            Ok(v) => v,
            // it cannot be read now, but is what this device last read: `mine` is made from it
            Err(e) => {
                if seen.is_none() || !b.list(name)?.iter().any(|(n, stamp)| n == name && Some(stamp) == seen.as_ref()) { return Err(e); }
                (b.put_stamped(name, &mine)?, mine)
            }
        };
        let now = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        // the next change is made from this one, and a refresh reads it from here
        if let Some(stamp) = stamp { self.stamps.insert(name.into(), stamp); }
        Ok(now)
    }

    /// Uploads added together, as an import adds them (`make`, `place`,
    /// `store`, `commit`); the library held throughout.
    pub fn add(&mut self, b: &dyn Blobs, files: Vec<Upload>, now: i64) -> Result<Vec<Added>, String> {
        Self::writable(b)?;
        let fp_key = self.fp_key;
        let made: Vec<Made> = import_pool().install(|| files.into_par_iter().map(|up| make(&fp_key, up)).collect());
        let mut out = Vec::new();
        let mut ready: Vec<Ready> = Vec::new();
        for mut m in made {
            // the same bytes as one not yet in the library: that one goes in
            // first, so this one is compared with it
            if ready.iter().any(|r| r.may_match(&m)) { out.extend(self.finish(b, std::mem::take(&mut ready), now)?); }
            let placed = self.place(b, &mut m)?;
            match store(b, m, placed) {
                Ok(r) => ready.push(r),
                Err(e) => { out.extend(self.finish(b, std::mem::take(&mut ready), now)?); out.push(Added::Failed(e)); }
            }
        }
        out.extend(self.finish(b, ready, now)?);
        Ok(out)
    }

    /// Stored uploads named in storage (`sources_done`), then committed.
    pub fn finish(&mut self, b: &dyn Blobs, ready: Vec<Ready>, now: i64) -> Result<Vec<Added>, String> {
        if ready.is_empty() { return Ok(Vec::new()); }
        if let Err(e) = b.sources_done() { return Ok(Self::not_sent(&ready, &e)); }
        self.commit(b, ready, now)
    }
    pub(crate) fn not_sent(ready: &[Ready], e: &str) -> Vec<Added> { ready.iter().map(|r| Added::Failed(format!("{}: {e}", r.name))).collect() }

    // what these changes read of storage, read before they are made (shared.rs):
    // the packs new tiles go into,
    pub(crate) fn commit_months(ready: &[Ready]) -> Vec<u32> { ready.iter().filter(|r| r.grid.is_some()).map(|r| month_of(&r.item)).collect::<BTreeSet<_>>().into_iter().collect() }
    pub(crate) fn months_read(b: &dyn Blobs, months: &[u32]) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for (size, m) in [Size::Grid, Size::Grid2x].into_iter().flat_map(|s| months.iter().map(move |m| (s, m))) {
            let prefix = format!("photos/p/{}/{m}-", size.name());
            let last = b.list(&prefix)?.into_iter().filter_map(|(n, _)| Some((n[prefix.len()..].parse::<u64>().ok()?, n))).max();
            out.extend(last.map(|(_, n)| n));
        }
        Ok(out)
    }
    // the entries that leave Trash and every pack of a month with a tile of theirs,
    pub(crate) fn purge_reads(&self, now: i64, all: bool, open: bool) -> Vec<String> {
        std::iter::once("photos/settings".to_string()).chain(self.lib.items.values().filter(|i| self.leaves(i, now, all, open)).flat_map(|i| self.purge_needs(i))).collect()
    }
    fn purge_needs(&self, i: &Item) -> Vec<String> {
        let mut out = vec![entry_name(&i.id)];
        for size in [Size::Grid, Size::Grid2x] {
            let months = [Some(month_of(i)), self.packs.at.get(&at_key(size, &i.id)).and_then(|n| pack_month(n))];
            out.extend(months.into_iter().flatten().flat_map(|m| self.packs.names.get(&format!("{}/{m}", size.name())).cloned().unwrap_or_default()));
        }
        out
    }
    // and the marks of originals, with every record changed since the refresh:
    // one of them may refer to a marked original
    pub(crate) fn gc_reads(&self, b: &dyn Blobs) -> Result<Vec<String>, String> {
        let mut out = self.changed_since(b)?;
        out.extend(b.list("photos/gone/")?.into_iter().map(|(n, _)| n));
        Ok(out)
    }
    // the entries and albums this device has not read as they are now
    fn changed_since(&self, b: &dyn Blobs) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for folder in ["photos/e/", "photos/a/"] {
            out.extend(b.list(folder)?.into_iter().filter(|(n, s)| self.stamps.get(n) != Some(s)).map(|(n, _)| n));
        }
        Ok(out)
    }
    pub(crate) fn weekly_due(&self, now: i64) -> bool { now.saturating_sub(self.last_weekly) >= WEEK || now < self.last_weekly }
    pub(crate) fn weekly_done(&mut self, now: i64) -> Result<(), String> { self.last_weekly = now; self.save() }

    // Emptying Trash takes hidden photos only while Hidden is open; their
    // retention running out takes them whenever
    fn leaves(&self, i: &Item, now: i64, all: bool, open: bool) -> bool {
        let keep = i64::from(self.lib.trash_days) * core::DAY;
        i.trashed.is_some_and(|t| (all && (open || !i.hidden)) || now.saturating_sub(t) >= keep)
    }

    /// A file too large to hold whole (BIG and up), read twice through
    /// `open`: once for its fingerprint, hash and kind, once into storage.
    /// A video is kept streamable (`mp4::streamed`). It never shares
    /// another upload's bytes: a new copy is never a loss (photos.md,
    /// Duplicates).
    pub fn add_big(&mut self, b: &dyn Blobs, open: Opener, up: Upload, now: i64) -> Result<Added, String> {
        Self::writable(b)?;
        let mut m = make_big(&self.fp_key, open, up)?;
        let placed = self.place(b, &mut m)?;
        let r = match store(b, m, placed) {
            Ok(r) => r,
            Err(e) => return Ok(Added::Failed(e)),
        };
        if let Err(e) = b.sources_done() { return Ok(Added::Failed(format!("{}: {e}", r.name))); }
        Ok(self.commit(b, vec![r], now)?.pop().unwrap_or_else(|| Added::Failed("nothing added".into())))
    }

    /// Where a made upload's original goes: a stored copy it is identical
    /// to, byte for byte, or a new key. Reads the library only; the bytes
    /// it compared are let go.
    pub fn place(&self, b: &dyn Blobs, m: &mut Made) -> Result<Placed, String> {
        let original_bytes = m.original.take();
        // a name that can't be looked up ends the search: a storage closed by
        // a lock answers so for every name there is
        let closed = std::cell::OnceCell::new();
        let taken = |key: &str| {
            let n = original(key);
            match b.list(&n) {
                Ok(l) => l.iter().any(|(m, _)| *m == n) || b.get(&mark(key)).is_ok(),
                Err(e) => { let _ = closed.set(e); false }
            }
        };
        let place = match &original_bytes {
            Some(bytes) => self.lib.place_with(&m.fp, m.len, |content| {
                // a marked original is never shared, whatever it holds
                if b.get(&mark(content)).is_ok() { return Ok(false); }
                Ok(kept::restore(&b.get(&original(content))?, &CODECS)? == *bytes)
            }, taken),
            None => self.lib.place_with(&m.fp, m.len, |_| Ok(false), taken),
        };
        let id: [u8; 32] = match m.up.given.id {
            Some(id) => id,
            None => commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?,
        };
        Ok(match place {
            Keep::Same(content) => Placed { content, shared: true, id },
            Keep::New(content) => match closed.into_inner() {
                Some(e) => return Err(e),
                None => Placed { content, shared: false, id },
            },
        })
    }

    /// Whether this entry's original is the file with this hash (blake3 of its
    /// every byte), as its kept form records it.
    pub fn made_from(&self, b: &dyn Blobs, id: &[u8; 32], hash: &[u8; 32]) -> Result<bool, String> {
        let i = self.lib.get(id).ok_or("no such photo")?;
        Ok(b.get_range(&original(&i.content), 13, 32)? == hash)
    }

    /// The entry a placed upload would double: its bytes are stored already,
    /// compared one by one (`place`).
    pub fn already(&self, p: &Placed) -> Option<[u8; 32]> {
        if p.shared { self.lib.holding(&p.content) } else { None }
    }

    /// The files without which this entry is lost: its record and its
    /// original. The pictures of it are made again from that.
    pub fn kept_in(&self, id: &[u8; 32]) -> Option<[String; 2]> {
        self.lib.get(id).map(|i| [entry_name(id), original(&i.content)])
    }

    /// Made uploads, stored, become entries: each written alone, their
    /// tiles into their months' packs. The library is held only for this.
    pub fn commit(&mut self, b: &dyn Blobs, ready: Vec<Ready>, now: i64) -> Result<Vec<Added>, String> {
        let mut out: Vec<Option<Added>> = Vec::new();
        let mut held = Vec::new();
        for r in ready {
            let Ready { name, shared, item, grid } = r;
            let item = Item { changed: now, place: item.place.clone().filter(on_earth), ..item };
            if let Err(e) = self.lib.add(item.clone()).and_then(|()| Self::original_kept(b, &item.content).inspect_err(|_| { self.lib.drop_entry(&item.id); })) {
                out.push(Some(Added::Failed(format!("{name}: {e}"))));
                continue;
            }
            held.push((out.len(), name, shared, item, grid));
            out.push(None);
        }
        // the thumbnails first: one for an entry that is then not written is
        // never shown, an entry without them would show blank for good
        let mut tiles: BTreeMap<(&'static str, u32), Tiles> = BTreeMap::new();
        for (_, _, _, item, grid) in &held {
            if let Some((g, g2)) = grid {
                tiles.entry((Size::Grid.name(), month_of(item))).or_default().push((item.id, g.clone()));
                tiles.entry((Size::Grid2x.name(), month_of(item))).or_default().push((item.id, g2.clone()));
            }
        }
        let mut blank: BTreeMap<u32, String> = BTreeMap::new();
        for ((size, month), new) in tiles {
            let size = if size == Size::Grid.name() { Size::Grid } else { Size::Grid2x };
            if let Err(e) = self.add_tiles(b, size, month, new) { blank.insert(month, e); }
        }
        // then each entry, told for itself
        for (at, name, shared, item, grid) in held {
            let id = item.id;
            let wrote = match grid.and_then(|_| blank.get(&month_of(&item))) {
                Some(e) => Err(e.clone()),
                None => serde_json::to_vec(&item).map_err(|e| e.to_string()).and_then(|x| b.put_stamped(&entry_name(&id), &x)),
            };
            out[at] = Some(match wrote {
                Ok(stamp) => { if let Some(stamp) = stamp { self.stamps.insert(entry_name(&id), stamp); } Added::Entry { id, shared } }
                Err(e) => { self.lib.drop_entry(&id); Added::Failed(format!("{name}: {e}")) }
            });
        }
        // what is stored stays stored: this device's own note of it is read
        // again from storage if it is not kept
        if let Err(e) = self.save() { eprintln!("photos: added, this device's note of it not kept: {e}"); }
        let out: Vec<Added> = out.into_iter().flatten().collect();
        // a picture and the film of its moment are one photo from here on: this is
        // where every way in ends. One that is not joined stays two, and nothing is lost
        let new: Vec<[u8; 32]> = out.iter().filter_map(|a| match a { Added::Entry { id, .. } => Some(*id), Added::Failed(_) => None }).collect();
        self.join_moments(b, &new, now);
        Ok(out)
    }

    pub(crate) fn add_tiles(&mut self, b: &dyn Blobs, size: Size, month: u32, new: Tiles) -> Result<(), String> {
        let key = format!("{}/{month}", size.name());
        let prefix = format!("photos/p/{key}-");
        // the last pack in storage now, not at this device's last look:
        // another device may have added to it, or started the next
        let listed: BTreeMap<u64, String> = b.list(&prefix)?.into_iter().filter_map(|(n, stamp)| Some((n[prefix.len()..].parse().ok()?, stamp))).collect();
        let mut at = listed.keys().next_back().copied().unwrap_or(0);
        let mut left = new;
        while !left.is_empty() {
            let name = format!("{prefix}{at}");
            let seen = listed.get(&at);
            at += 1;
            let mut fits = 0;
            let mut with = |mut all: Tiles| {
                fits = pack::room(size, &all, &left);
                all.retain(|(id, _)| !left[..fits].iter().any(|(new, _)| new == id));
                all.extend(left[..fits].iter().cloned());
                (fits > 0).then(|| pack::build(&all.iter().map(|(id, t)| (*id, t.as_slice())).collect::<Vec<_>>()))
            };
            // written on what was read, joined with what another device put
            // there since; no box is asked, for the library is held
            let wrote = match seen {
                Some(stamp) => b.get(&name).and_then(|before| match with(pack::tiles(&before)?) {
                    Some(mine) => b.change(&name, joined::pack, Some(stamp), &before, &mine).map(|(_, now)| now),
                    None => Ok(before),
                }),
                // what is told of a new one was emptied from Trash: not taken up again
                None => b.update_here(&name, joined::pack, &mut |_| Ok(with(Vec::new()))).and_then(|now| now.ok_or("a pack of grid pictures was not written".into())),
            };
            let now = match wrote {
                Ok(now) => now,
                // one that cannot be read now is left as it is: the next one
                Err(e) if seen.is_some() => { eprintln!("photos: {name} left as it is: {e}"); continue; }
                Err(e) => return Err(e),
            };
            left.drain(..fits);
            self.pack_now(b, &key, &name, &now)?;
        }
        Ok(())
    }

    // a pack as this device just wrote it, known here without reading it back
    fn pack_now(&mut self, b: &dyn Blobs, key: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
        let size = key.split('/').next().unwrap_or_default();
        self.let_go(name);
        self.recent.put(name, bytes);
        for (id, _) in pack::table(bytes)? { self.packs.at.insert(format!("{size}/{}", hex::encode(id)), name.into()); }
        // its conflict copies are in it
        let copy = format!("{name} (conflict from ");
        self.packs.stamps.retain(|n, _| !n.starts_with(&copy));
        if let Some((_, stamp)) = b.list(name)?.into_iter().find(|(n, _)| n == name) { self.packs.stamps.insert(name.into(), stamp); }
        let names = self.packs.names.entry(key.into()).or_default();
        names.retain(|n| !n.starts_with(&copy));
        if !names.iter().any(|n| n == name) { names.push(name.into()); }
        Ok(())
    }

    fn write_packs(&mut self, b: &dyn Blobs, size: Size, month: u32, mut kept_names: Vec<String>, first: usize, all: Tiles) -> Result<(), String> {
        let key = format!("{}/{month}", size.name());
        let old = self.packs.names.get(&key).cloned().unwrap_or_default();
        let sizes: Vec<([u8; 32], usize)> = all.iter().map(|(id, t)| (*id, t.len())).collect();
        let by_id: BTreeMap<[u8; 32], &Vec<u8>> = all.iter().map(|(id, t)| (*id, t)).collect();
        for (n, (_, ids)) in pack::plan(month, size, &sizes).iter().enumerate() {
            let name = format!("photos/p/{}/{month}-{}", size.name(), first + n);
            let thumbs: Vec<([u8; 32], &[u8])> = ids.iter().map(|id| (*id, by_id[id].as_slice())).collect();
            let bytes = pack::build(&thumbs);
            b.put(&name, &bytes)?;
            self.let_go(&name);
            self.recent.put(&name, &bytes);
            // its stamp now: a refresh does not read back what this device wrote
            if let Some((_, stamp)) = b.list(&name)?.into_iter().find(|(n, _)| *n == name) { self.packs.stamps.insert(name.clone(), stamp); }
            for id in ids { self.packs.at.insert(at_key(size, id), name.clone()); }
            kept_names.push(name);
        }
        // packs past the new last one are gone
        for stale in old.iter().filter(|n| !kept_names.contains(n)) {
            b.delete(stale)?;
            self.let_go(stale);
            self.packs.stamps.remove(stale);
        }
        self.packs.names.insert(key, kept_names);
        Ok(())
    }

    // a pack from memory, the recent cache, or storage (then kept in both)
    fn pack_bytes(&self, b: &dyn Blobs, name: &str) -> Result<Arc<Vec<u8>>, String> {
        if let Some(hit) = self.tiles.get(name) { return Ok(hit); }
        self.turns.again(name);
        let one = self.one_fetch(name);
        let _one = one.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = self.tiles.get(name) { return Ok(hit); }
        let bytes = match self.recent.get(name) {
            Some(have) => have,
            None => { let _turn = self.turns.wait(name); let got = b.get(name)?; self.keeping(name, || self.recent.keep(name, got.clone())); got }
        };
        let bytes = Arc::new(bytes);
        self.keeping(name, || { self.tiles.put(name, bytes.clone()); });
        Ok(bytes)
    }

    /// Videos and HEIC an earlier version dated by when their file was
    /// copied, not yet read again (the dating pass, photos.md).
    pub fn undated(&self) -> Vec<[u8; 32]> {
        self.lib.items.values().filter(|i| !i.dated && i.trashed.is_none() && (i.media == 1 || i.kind == "heic")).map(|i| i.id).collect()
    }

    /// When the file itself says it was made, and the offset where: a
    /// video's movie header (from its opening bytes), a HEIC's EXIF.
    pub fn own_date(&self, b: &dyn Blobs, id: &[u8; 32]) -> Result<Option<(i64, Option<i16>)>, String> {
        let item = self.get(id, true).ok_or("no such photo")?;
        if item.media == 1 {
            let (head, _) = self.video_range(b, id, true, 0, OWN_DATE_HEAD)?;
            return Ok(mp4::created_head(&head).map(|t| (t, None)));
        }
        let d = exif::read(&self.original(b, id, true)?);
        Ok(d.taken.map(|t| (t, d.offset_minutes)))
    }

    fn join_moments(&mut self, b: &dyn Blobs, of: &[[u8; 32]], now: i64) {
        for (film, picture) in self.lib.moments(of) {
            if let Err(e) = self.change_own(b, &film, now, |l| l.join(&film, &picture)) { eprintln!("photos: a Live Photo's two files not joined: {e}"); }
        }
    }

    /// What the file of one of `Library::unasked` says of its moment.
    pub fn own_moment(&self, b: &dyn Blobs, id: &[u8; 32]) -> Result<live::Moment, String> {
        let film = self.get(id, true).ok_or("no such photo")?.media == 1;
        if film {
            let of = live::moment(&self.video_range(b, id, true, 0, OWN_DATE_HEAD)?.0, true);
            if of.mark.is_some() { return Ok(of); }
        }
        Ok(live::moment(&self.original(b, id, true)?, film))
    }
    /// It is noted, and the two are joined where this was the last thing missing.
    pub fn asked(&mut self, b: &dyn Blobs, id: &[u8; 32], m: &live::Moment, now: i64) -> Result<(), String> {
        self.change_own(b, id, now, |l| { l.items.get_mut(&hex::encode(id)).ok_or("no such photo")?.set_moment(m); Ok(()) })?;
        self.join_moments(b, &[*id], now);
        Ok(())
    }

    /// The entry dated from its own file (`own_date`), once: moved to that
    /// date when the one it has is a later copy's. Whether it moved.
    pub fn redate(&mut self, b: &dyn Blobs, id: &[u8; 32], own: Option<(i64, Option<i16>)>, now: i64) -> Result<bool, String> {
        let mut moved = false;
        self.change_own(b, id, now, |l| { moved = l.redate(id, own)?; Ok(()) })?;
        Ok(moved)
    }

    /// Photos whose screen picture is stored and whose grid picture is not:
    /// an earlier version could write over another device's (`draw_again`).
    pub fn undrawn(&self, b: &dyn Blobs) -> Result<Vec<[u8; 32]>, String> {
        let without: Vec<[u8; 32]> = self.lib.items.values().filter(|i| i.trashed.is_none() && !(self.packed(Size::Grid, &i.id) && self.packed(Size::Grid2x, &i.id))).map(|i| i.id).collect();
        // a pack not read may be the one that holds it
        if without.is_empty() || !self.unread.is_empty() { return Ok(Vec::new()); }
        let screens: BTreeSet<String> = b.list("photos/s/")?.into_iter().map(|(n, _)| n).collect();
        Ok(without.into_iter().filter(|id| screens.contains(&screen_name(id))).collect())
    }

    /// The grid pictures of an `undrawn` photo, made with no library held
    /// from its stored screen picture (upright already), into its month.
    pub fn draw_again(&mut self, b: &dyn Blobs, id: &[u8; 32], r: &commonty_photos_render::Renditions) -> Result<(), String> {
        Self::writable(b)?;
        let month = month_of(self.get(id, true).ok_or("no such photo")?);
        self.add_tiles(b, Size::Grid, month, vec![(*id, r.grid.clone())])?;
        self.add_tiles(b, Size::Grid2x, month, vec![(*id, r.grid2x.clone())])?;
        self.save()
    }

    /// Videos and HEIC the grid has no picture for: a frame of their own
    /// gives them one (`add_frame`).
    pub fn pictureless(&self) -> Vec<[u8; 32]> {
        self.lib.items.values().filter(|i| i.trashed.is_none() && (i.media == 1 || i.kind == "heic") && !self.has_tile(&i.id)).map(|i| i.id).collect()
    }

    /// The opening bytes of a video's own file, or a HEIC whole: what a
    /// frame is made from on this device.
    pub fn frame_source(&self, b: &dyn Blobs, id: &[u8; 32]) -> Result<(Vec<u8>, u64), String> {
        let item = self.get(id, true).ok_or("no such photo")?;
        if item.media == 1 {
            let (mut got, total) = self.video_range(b, id, true, 0, FRAME_HEAD)?;
            while (got.len() as u64) < FRAME_HEAD.min(total) {
                let (more, _) = self.video_range(b, id, true, got.len() as u64, FRAME_HEAD - got.len() as u64)?;
                if more.is_empty() { break; }
                got.extend_from_slice(&more);
            }
            return Ok((got, total));
        }
        let all = self.original(b, id, true)?;
        let n = all.len() as u64;
        Ok((all, n))
    }

    /// A frame of the entry's own (a JPEG: a video's first picture, a HEIC
    /// decoded) made into its grid tiles and screen pictures, through the
    /// same packs and storage as an upload's.
    pub fn add_frame(&mut self, b: &dyn Blobs, id: &[u8; 32], jpeg: &[u8]) -> Result<(), String> {
        let r = commonty_photos_render::make(jpeg)?;
        Self::send_screens(b, id, &r)?;
        self.framed(b, id, &r)
    }
    // its larger pictures on the boxes; then its tiles into its month's packs
    pub(crate) fn send_screens(b: &dyn Blobs, id: &[u8; 32], r: &commonty_photos_render::Renditions) -> Result<(), String> {
        Self::writable(b)?;
        b.put_source(&screen_name(id), &mut std::io::Cursor::new(&r.screen), r.screen.len() as u64)?;
        b.put_source(&half_name(id), &mut std::io::Cursor::new(&r.half), r.half.len() as u64)?;
        b.sources_done()
    }
    pub(crate) fn framed(&mut self, b: &dyn Blobs, id: &[u8; 32], r: &commonty_photos_render::Renditions) -> Result<(), String> {
        let month = self.month_now(id).ok_or("no such photo")?;
        self.add_tiles(b, Size::Grid, month, vec![(*id, r.grid.clone())])?;
        self.add_tiles(b, Size::Grid2x, month, vec![(*id, r.grid2x.clone())])?;
        self.save()
    }
    pub(crate) fn month_now(&self, id: &[u8; 32]) -> Option<u32> { self.get(id, true).map(month_of) }

    /// Raw files the grid has no picture for: an earlier version kept them
    /// without one (a raw it did not know, or one too large to read whole),
    /// or its pictures were never stored. Known by their kind, or by their
    /// name where an earlier version took them for something else (a CR3
    /// for a video, an ORF or RW2 for an unknown file). Their own preview,
    /// read in parts, gives them one (`raw_picture`, `add_raw`).
    pub fn rawless(&self) -> Vec<[u8; 32]> {
        self.lib.items.values().filter(|i| i.trashed.is_none() && !self.has_tile(&i.id) && (is_raw_kind(&i.kind) || raw_name(&i.name)))
            .map(|i| i.id).collect()
    }

    /// A raw entry's largest preview a decoder draws, its details and its
    /// kind, read from its stored original in two parts: its first bytes,
    /// then the preview. Never the whole file, unless an earlier version
    /// kept it in another form (a CR3 kept as a video). None when it has
    /// no preview this device draws.
    pub fn raw_picture(&self, b: &dyn Blobs, id: &[u8; 32]) -> Result<Option<RawPicture>, String> {
        let item = self.get(id, true).ok_or("no such photo")?;
        let name = original(&item.content);
        let head = b.get_range(&name, 0, (kept::HEAD + raw::HEAD) as u64)?;
        let (codec, len) = kept::head(&head)?;
        let body = &head[kept::HEAD..];
        let kind = kept::sniff(body);
        if !raw::is_raw(kind) { return Ok(None); }
        if codec != kept::STORED {
            let all = kept::restore(&b.get(&name)?, &CODECS)?;
            return Ok(raw::preview(&all).map(|p| RawPicture { jpeg: p.to_vec(), details: raw::details(&all, Some(p)), kind }));
        }
        for s in raw::previews(body, len).into_iter().take(3) {
            let jpeg = b.get_range(&name, kept::HEAD as u64 + s.at, s.len)?;
            if jpeg.len() as u64 == s.len && raw::drawable(&jpeg) {
                return Ok(Some(RawPicture { details: raw::details(body, Some(&jpeg)), jpeg, kind }));
            }
        }
        Ok(None)
    }

    /// A raw entry given its grid tiles and screen pictures, made with no
    /// library held from its preview (`raw_picture`, then
    /// `commonty_photos_render::picture`), through the same packs and
    /// storage as an upload's; the entry made a raw one of its preview's
    /// size, dated from its own file by `redate`'s rule (`raw_seen`).
    pub fn add_raw(&mut self, b: &dyn Blobs, id: &[u8; 32], p: &RawPicture, r: &commonty_photos_render::Renditions, now: i64) -> Result<(), String> {
        Self::send_screens(b, id, r)?;
        self.raw_seen(b, id, p, r, now)?;
        self.framed(b, id, r)
    }
    // the entry first: its tiles go into the month it then shows under
    pub(crate) fn raw_seen(&mut self, b: &dyn Blobs, id: &[u8; 32], p: &RawPicture, r: &commonty_photos_render::Renditions, now: i64) -> Result<(), String> {
        let kind = format!("{:?}", p.kind).to_lowercase();
        let own = p.details.taken.map(|t| (t, p.details.offset_minutes));
        let camera = p.details.camera.clone();
        self.change_own(b, id, now, |l| l.raw_seen(id, &kind, (r.width, r.height), camera, own).map(|_| ()))
    }

    // whether a pack is known for this very tile (none ever is for a whole picture)
    pub(crate) fn packed(&self, size: Size, id: &[u8; 32]) -> bool { self.packs.at.contains_key(&at_key(size, id)) }

    /// Whether the grid has a picture for this entry: none for what this
    /// device cannot draw (a video, HEIC, a file too large to read whole).
    pub fn has_tile(&self, id: &[u8; 32]) -> bool { self.packs.at.contains_key(&at_key(Size::Grid, id)) }

    /// The packs of the grid's pictures, each with its stamp and which photos
    /// it holds of those shown while Hidden is locked: what a glance is kept
    /// of (photos_glance.rs).
    pub fn grid_packs(&self) -> BTreeMap<String, (String, BTreeSet<[u8; 32]>)> {
        let mut out: BTreeMap<String, (String, BTreeSet<[u8; 32]>)> = BTreeMap::new();
        for i in self.lib.items.values().filter(|i| !i.hidden && self.shown(i, false)) {
            let Some(name) = self.packs.at.get(&at_key(Size::Grid, &i.id)) else { continue };
            out.entry(name.clone()).or_insert_with(|| (self.packs.stamps.get(name).cloned().unwrap_or_default(), BTreeSet::new())).1.insert(i.id);
        }
        out
    }

    /// A pack this device holds already, never read from storage.
    pub fn pack_held(&self, name: &str) -> Option<Arc<Vec<u8>>> { self.tiles.get(name).or_else(|| self.recent.get(name).map(Arc::new)) }

    /// Whether a pack read before anyone looked at it is to be kept: up to
    /// half the recent cache, so that nothing viewed goes for it.
    pub fn room_ahead(&self) -> bool { self.recent.bytes() < self.recent.cap() / 2 }

    /// Whether a pack is on this device's disk.
    pub fn pack_kept(&self, name: &str) -> bool { self.recent.has(name) }

    /// A pack nobody looked at yet, from this device or read from storage,
    /// and then kept while there is room; never put among the packs in memory,
    /// which are the screen's.
    pub fn pack_ahead(&self, b: &dyn Blobs, name: &str) -> Result<Arc<Vec<u8>>, String> {
        let one = self.one_fetch(name);
        let _one = one.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(here) = self.pack_held(name) { return Ok(here); }
        let _turn = self.turns.wait(name);
        let got = b.get(name)?;
        if self.room_ahead() { self.keeping(name, || self.recent.keep(name, got.clone())); }
        Ok(Arc::new(got))
    }

    /// Whether a pack is held here (memory or the recent cache), without
    /// reading it: what is drawn first (photos.md, Browsing).
    pub fn held(&self, size: Size, id: &[u8; 32]) -> bool {
        self.packs.at.get(&at_key(size, id)).is_some_and(|n| self.tiles.has(n) || self.recent.has(n))
    }

    pub fn image(&self, b: &dyn Blobs, size: Size, id: &[u8; 32], open: bool) -> Result<Vec<u8>, String> {
        let Some(item) = self.get(id, open) else { return Err("no such photo".into()) };
        // a hidden photo's pictures are never kept on this device
        let keep = !item.hidden;
        match size {
            Size::Screen | Size::Half => {
                let name = if size == Size::Half { half_name(id) } else { screen_name(id) };
                if let Some(hit) = self.screens.get(&name) { return Ok(hit.to_vec()); }
                let one = self.one_fetch(&name);
                let _one = one.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(hit) = self.screens.get(&name) { return Ok(hit.to_vec()); }
                let bytes = match self.recent.get(&name) {
                    Some(have) => have,
                    None => match b.get(&name) {
                        Ok(got) => { if keep { self.keeping(&name, || self.recent.keep(&name, got.clone())); } got }
                        // a photo kept before halves were made: its whole one
                        Err(_) if size == Size::Half => { drop(_one); return self.image(b, Size::Screen, id, open); }
                        Err(e) => return Err(e),
                    },
                };
                if keep { self.keeping(&name, || { self.screens.put(&name, Arc::new(bytes.clone())); }); }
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

    /// A screen picture this device already holds (memory or its own
    /// disk), never a hidden photo's and never from the network: what
    /// fitting ahead works from.
    pub fn screen_local(&self, id: &[u8; 32], size: Size) -> Option<Arc<Vec<u8>>> {
        self.get(id, false)?;
        let local = |name: String| self.screens.get(&name).or_else(|| self.recent.get(&name).map(Arc::new));
        match size {
            Size::Half => local(half_name(id)).or_else(|| local(screen_name(id))),
            _ => local(screen_name(id)),
        }
    }

    /// A video's opening seconds: where its playable file starts in the
    /// kept form, and its first bytes; from memory, the recent cache, or
    /// read from storage and kept there.
    pub fn video_head(&self, b: &dyn Blobs, id: &[u8; 32], open: bool) -> Result<(u64, Arc<Vec<u8>>), String> {
        let item = self.get(id, open).ok_or("no such photo")?;
        if item.media != 1 { return Err("not a video".into()); }
        let name = head_name(id);
        let held = match self.heads.get(&name) {
            Some(h) => h,
            None => {
                let one = self.one_fetch(&name);
                let _one = one.lock().unwrap_or_else(|e| e.into_inner());
                let bytes = match self.heads.get(&name).map(|h| h.to_vec()).or_else(|| self.recent.get(&name)) {
                    Some(h) => h,
                    None => {
                        let kept_head = b.get_range(&original(&item.content), 0, kept::HEAD as u64)?;
                        let at = kept::HEAD as u64 + mp4::playable_at(kept::head(&kept_head)?.0);
                        let first = b.get_range(&original(&item.content), at, head_len(item.bytes, u64::from(item.duration_ms)))?;
                        let h = [&at.to_be_bytes()[..], &first].concat();
                        if !item.hidden { self.keeping(&name, || self.recent.keep(&name, h.clone())); }
                        h
                    }
                };
                let h = Arc::new(bytes);
                if !item.hidden { self.keeping(&name, || { self.heads.put(&name, h.clone()); }); }
                h
            }
        };
        let at = u64::from_be_bytes(held.get(..8).ok_or("a damaged video head")?.try_into().map_err(|_| "a damaged video head")?);
        Ok((at, held))
    }

    /// Part of a video's playable file, at most MOST_READ from `start`, and
    /// the file's whole length: from its opening seconds on this device
    /// when they hold it, else read from storage.
    pub fn video_range(&self, b: &dyn Blobs, id: &[u8; 32], open: bool, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
        let total = self.get(id, open).ok_or("no such photo")?.bytes;
        if start >= total { return Err("past the video's end".into()); }
        let len = len.min(MOST_READ).min(total - start);
        let (at, head) = self.video_head(b, id, open)?;
        let first = &head[8..];
        if let Ok(s) = usize::try_from(start) {
            if s < first.len() {
                let e = usize::try_from(start + len).unwrap_or(usize::MAX).min(first.len());
                return Ok((first[s..e].to_vec(), total));
            }
        }
        let item = self.get(id, open).ok_or("no such photo")?;
        Ok((b.get_range(&original(&item.content), at + start, len)?, total))
    }

    /// Part of the film of a picture, as `video_range` gives a video's: of the
    /// one that came beside it, or of the one inside its own file. None for a
    /// picture shown with edits (`Library::moving`).
    pub fn film_range(&self, b: &dyn Blobs, id: &[u8; 32], open: bool, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
        let item = self.get(id, open).ok_or("no such photo")?;
        if item.media == 1 { return self.video_range(b, id, open, start, len); }
        if !commonty_photos_core::motion::shows(item.edits.as_ref()) { return Err("its film would show what the edits leave out".into()); }
        if let Some(film) = self.lib.parts(id).first() { return self.video_range(b, film, open, start, len); }
        let (at, n) = item.inside().ok_or("it has no film")?;
        let name = head_name(id);
        let film = match self.heads.get(&name) {
            Some(f) => f,
            None => {
                let one = self.one_fetch(&name);
                let _one = one.lock().unwrap_or_else(|e| e.into_inner());
                match self.heads.get(&name) { Some(f) => f, None => {
                    let file = self.original(b, id, open)?;
                    let range = usize::try_from(at).ok().zip(at.checked_add(n).and_then(|e| usize::try_from(e).ok())).and_then(|(a, e)| file.get(a..e)).ok_or("its film is not there")?;
                    let kept = kept::keep_streamable(range, &mp4::Faststart);
                    let from = kept::HEAD + mp4::playable_at(kept::head(&kept)?.0) as usize;
                    let f = Arc::new(kept.get(from..).ok_or("its film is not there")?.to_vec());
                    if !item.hidden { self.keeping(&name, || { self.heads.put(&name, f.clone()); }); }
                    f
                } }
            }
        };
        let total = film.len() as u64;
        if start >= total { return Err("past the film's end".into()); }
        let end = start + len.min(MOST_READ).min(total - start);
        Ok((film[start as usize..end as usize].to_vec(), total))
    }

    pub fn prefetch(&self, b: &dyn Blobs, size: Size, month: u32) {
        for name in self.packs.names.get(&format!("{}/{month}", size.name())).cloned().unwrap_or_default() {
            let _ = self.pack_bytes(b, &name);
        }
    }

    pub fn original(&self, b: &dyn Blobs, id: &[u8; 32], open: bool) -> Result<Vec<u8>, String> {
        read_original(b, &self.original_at(id, open)?)
    }

    /// Where its original is kept, so it can be read (`read_original`) with
    /// the library let go: it may come from a box.
    pub fn original_at(&self, id: &[u8; 32], open: bool) -> Result<String, String> {
        Ok(original(&self.get(id, open).ok_or("no such photo")?.content))
    }

    // The one place Hidden is kept out (photos.md, Browsing): every view,
    // count, month, album and picture asks here. A hidden entry shows only
    // while Hidden is open, and the Hidden views only then.
    fn shown(&self, i: &Item, open: bool) -> bool { open || !(i.hidden || self.lib.lead(i).is_some_and(|l| l.hidden)) }
    fn visible(&self, view: View, open: bool) -> Vec<Entry> {
        if matches!(view, View::Hidden | View::HiddenTrash) && !open { return Vec::new(); }
        let all = self.lib.items.values().filter(|i| self.shown(i, open) && self.lib.lead(i).is_none() && match view {
            View::Timeline => !i.hidden && i.trashed.is_none() && !i.archived(),
            View::Archive => !i.hidden && i.trashed.is_none() && i.archived(),
            View::Favourites => i.favourite && !i.hidden && i.trashed.is_none(),
            View::Hidden => i.hidden && i.trashed.is_none(),
            View::HiddenTrash => i.hidden && i.trashed.is_some(),
            View::Trash => i.trashed.is_some(),
        }).map(core::entry).collect();
        if view == View::Timeline { crate::closed::as_one(&self.closed(), all) } else { all }
    }

    pub fn summary(&self, view: View, open: bool) -> Vec<index::Month> {
        let (summary, _) = index::build(&self.visible(view, open));
        index::read_summary(&summary).unwrap_or_default()
    }

    pub fn month(&self, view: View, month: u32, open: bool) -> Vec<Entry> {
        let mut out: Vec<Entry> = self.visible(view, open).into_iter().filter(|e| e.month() == month).collect();
        out.sort_by(|a, b| b.taken.cmp(&a.taken).then(a.id.cmp(&b.id)));
        out
    }

    /// All photos, in no order, archived ones too: Hidden and Trash never show here.
    pub fn timeline(&self) -> Vec<&Item> {
        self.lib.items.values().filter(|i| self.shown(i, false) && i.trashed.is_none() && self.lib.lead(i).is_none()).collect()
    }

    /// A view's photos in the grid's order, each with its month: `summary`
    /// and every `month`, read once.
    pub fn listed(&self, view: View, open: bool) -> Vec<(u32, [u8; 32])> {
        let mut all = self.visible(view, open);
        all.sort_by(index::newest);
        all.iter().map(|e| (e.month(), e.id)).collect()
    }

    /// The timeline's photos with a place, for the map: id, latitude,
    /// longitude, when taken; newest first. Hidden and Trash never show here.
    pub fn places(&self) -> Vec<([u8; 32], f64, f64, i64)> {
        let mut out: Vec<_> = self.lib.items.values()
            .filter(|i| self.shown(i, false) && !i.hidden && i.trashed.is_none() && self.lib.lead(i).is_none())
            .filter_map(|i| i.place.as_ref().filter(|p| p.lat.is_finite() && p.lon.is_finite() && p.lat.abs() <= 90.0 && p.lon.abs() <= 180.0).map(|p| (i.id, p.lat, p.lon, i.taken)))
            .collect();
        out.sort_by(|a, b| b.3.cmp(&a.3).then(a.0.cmp(&b.0)));
        out
    }

    /// An entry, if it is shown.
    pub fn get(&self, id: &[u8; 32], open: bool) -> Option<&Item> { self.lib.get(id).filter(|i| self.shown(i, open)) }

    /// Every id here is an entry that is shown, or the request is refused.
    pub fn check(&self, ids: &[[u8; 32]], open: bool) -> Result<(), String> {
        if ids.iter().all(|id| self.get(id, open).is_some()) { Ok(()) } else { Err("no such photo".into()) }
    }

    /// Albums, with only the entries shown (counts and covers too).
    pub fn albums_shown(&self, open: bool) -> Vec<(String, String, Vec<[u8; 32]>)> {
        self.lib.albums.iter().map(|(k, a)| (k.clone(), a.name.clone(),
            a.items.iter().filter(|id| self.get(id, open).is_some()).copied().collect())).collect()
    }

    /// Whether an entry's pictures may be kept by the window's cache.
    pub fn cacheable(&self, id: &[u8; 32]) -> bool { self.lib.get(id).is_some_and(|i| !i.hidden) }

    /// Change a photo and what is shown as part of it: hidden, in Trash or out of it, they are so together.
    pub fn change_all(&mut self, b: &dyn Blobs, id: &[u8; 32], now: i64, f: impl Fn(&mut Library, &[u8; 32]) -> Result<(), String>) -> Result<(), String> {
        // the photo itself last: cut off between, its parts show only as it does
        for i in self.lib.parts(id).iter().chain([id]) { self.change(b, i, now, |l| f(l, i))?; }
        Ok(())
    }

    /// Change one entry and write that entry alone.
    pub fn change(&mut self, b: &dyn Blobs, id: &[u8; 32], now: i64, f: impl FnOnce(&mut Library) -> Result<(), String>) -> Result<(), String> { self.change_by(b, id, now, false, Self::original_kept, f) }

    /// The same where it is no person's doing (an import, a file read again):
    /// it does not count as a person's change (`Item::untouched`).
    pub fn change_own(&mut self, b: &dyn Blobs, id: &[u8; 32], now: i64, f: impl FnOnce(&mut Library) -> Result<(), String>) -> Result<(), String> { self.change_by(b, id, now, true, Self::original_kept, f) }

    // `kept`: whether the original it then has is surely there
    pub(crate) fn change_if(&mut self, b: &dyn Blobs, id: &[u8; 32], now: i64, kept: fn(&dyn Blobs, &str) -> Result<(), String>, f: impl FnOnce(&mut Library) -> Result<(), String>) -> Result<(), String> { self.change_by(b, id, now, false, kept, f) }

    fn change_by(&mut self, b: &dyn Blobs, id: &[u8; 32], now: i64, own: bool, kept: fn(&dyn Blobs, &str) -> Result<(), String>, f: impl FnOnce(&mut Library) -> Result<(), String>) -> Result<(), String> {
        Self::writable(b)?;
        let before = self.lib.get(id).cloned().ok_or("no such photo")?;
        f(&mut self.lib)?;
        let mut mine = self.lib.get(id).cloned().ok_or("no such photo")?;
        // later than what it was made from, whatever this device's clock says
        mine.changed = now.max(before.changed.saturating_add(1));
        mine.place = mine.place.filter(on_earth);
        if !own { mine.touch(); }
        let wrote = kept(b, &mine.content).and_then(|_| self.write_over(b, &entry_name(id), joined::entry, &before, &mine));
        match wrote {
            Ok(item) => self.lib.take(item),
            Err(e) => { self.lib.take(before); return Err(e); }
        }
        self.save_entry(id)
    }

    /// Save an edit made over `over`, by someone who was shown every edit in
    /// `seen`. When what is stored by now holds another, saved by another
    /// device or put aside, nothing is saved and that is the answer: the
    /// person is asked. `instead`: such edits, once this one was chosen over
    /// them; they stay beside it.
    #[allow(clippy::too_many_arguments)]
    pub fn edit_over(&mut self, b: &dyn Blobs, id: &[u8; 32], now: i64, recipe: Option<Recipe>, over: Option<Recipe>, seen: &[Recipe], instead: &[Recipe]) -> Result<Option<Asked>, String> {
        Self::writable(b)?;
        let has = self.edits_now(b, id)?;
        let some = |r: Option<Recipe>| r.filter(|r| !r.is_empty());
        let (recipe, over) = (some(recipe), some(over));
        let seen: Vec<Recipe> = seen.iter().chain(&over).chain(&recipe).cloned().collect();
        let unseen = has.unseen(&seen);
        if !unseen.is_empty() || (has.edits != over && has.edits != recipe) { return Ok(Some(Asked { there: has.edits, unseen })); }
        self.write_edit(b, id, now, recipe, &seen, instead)?;
        Ok(None)
    }

    // as storage has them, not as this device last looked; what is not on this
    // device is as it last read it: an edit there is joined later, and kept aside
    fn edits_now(&mut self, b: &dyn Blobs, id: &[u8; 32]) -> Result<marks::Edits, String> {
        let there = b.update_here(&entry_name(id), joined::entry, &mut |_| Ok(None));
        if let Some(item) = there.ok().flatten().and_then(|x| serde_json::from_slice::<Item>(&x).ok()) { self.lib.take(item); }
        marks::read_here(b, self.lib.get(id).ok_or("no such photo")?)
    }

    /// Save an edit, or none, over whatever is there.
    pub fn edit(&mut self, b: &dyn Blobs, id: &[u8; 32], now: i64, recipe: Option<Recipe>) -> Result<(), String> {
        let seen = self.edits_now(b, id)?.unseen(&[]);
        self.write_edit(b, id, now, recipe, &seen, &[])
    }

    // what an entry cannot say of it goes beside it first (marks.rs)
    fn write_edit(&mut self, b: &dyn Blobs, id: &[u8; 32], now: i64, recipe: Option<Recipe>, seen: &[Recipe], instead: &[Recipe]) -> Result<(), String> {
        Self::writable(b)?;
        if let Some(r) = &recipe { r.check()?; }
        let recipe = recipe.filter(|r| !r.is_empty());
        let stored = self.lib.get(id).ok_or("no such photo")?.clone();
        // later than every edit this device knows of, and its record can know of
        // one whose entry is not here yet: else that one is shown, and this one lost
        let at = now.max(stored.changed.max(marks::latest(b, id)?).saturating_add(1));
        marks::save(b, &stored, recipe.as_ref(), seen, instead, at)?;
        if let Err(e) = self.change(b, id, at, |l| l.edit(id, recipe)) {
            // surely not written: what it would have been goes too
            let there = b.update_here(&entry_name(id), joined::entry, &mut |_| Ok(None)).ok().flatten().and_then(|x| serde_json::from_slice::<Item>(&x).ok());
            if there.is_some_and(|i| i.changed != at) { marks::take_back(b, id, at).map_err(|more| format!("{e}; {more}"))?; }
            return Err(e);
        }
        // not written now, it is told apart by the entry's time, and by the next save
        if let Err(e) = marks::settle(b, id, seen, instead, at) { eprintln!("photos: the marks' record is settled at the next save: {e}"); }
        Ok(())
    }

    /// An album made, changed or removed. Never refused while this device
    /// catches up: two devices' changes to an album are joined, and nothing
    /// of a photo's original is touched.
    pub fn album(&mut self, b: &dyn Blobs, album: &str, f: impl FnOnce(&mut Library) -> Result<(), String>) -> Result<(), String> {
        let before = self.lib.albums.get(album).cloned();
        f(&mut self.lib)?;
        let name = album_name(album);
        let wrote = match (&before, &self.lib.albums.get(album).cloned()) {
            (Some(before), Some(mine)) => self.write_over(b, &name, joined::album, before, mine).map(Some),
            (None, Some(mine)) => serde_json::to_vec(mine).map_err(|e| e.to_string()).and_then(|x| b.put_stamped(&name, &x)).map(|stamp| { if let Some(stamp) = stamp { self.stamps.insert(name.clone(), stamp); } Some(mine.clone()) }),
            (_, None) => b.delete(&name).map(|_| None),
        };
        // what is shown is what is stored: a change not written is taken back
        let failed = wrote.as_ref().err().cloned();
        match wrote.unwrap_or(before) {
            Some(a) => { self.lib.albums.insert(album.to_string(), a); }
            None => { self.lib.albums.remove(album); }
        }
        if let Some(e) = failed { return Err(e); }
        let mut left = Ok(());
        if !self.lib.albums.contains_key(album) && self.lib.details.remove(album).is_some() {
            left = b.delete(&format!("{DETAILS}{album}"));
        }
        // the album's going is kept though its details stay behind
        self.save().and(left)
    }

    /// An album and its details as they are, to be put back after a delete.
    pub fn album_kept(&self, album: &str) -> Option<(core::Album, core::Details)> {
        Some((self.lib.albums.get(album)?.clone(), self.lib.details.get(album).cloned().unwrap_or_default()))
    }

    /// An album deleted a moment ago, back as it was.
    pub fn album_restore(&mut self, b: &dyn Blobs, album: &str, (was, details): (core::Album, core::Details)) -> Result<(), String> {
        self.album(b, album, |l| {
            l.albums.insert(album.to_string(), was);
            Ok(())
        })?;
        if details != core::Details::default() { self.album_details(b, album, |d| *d = details)?; }
        Ok(())
    }

    /// An album's description, cover and kind of order.
    pub fn album_details(&mut self, b: &dyn Blobs, album: &str, f: impl FnOnce(&mut core::Details)) -> Result<(), String> {
        if !self.lib.albums.contains_key(album) { return Err("no such album".into()); }
        let before = self.lib.details.get(album).cloned().unwrap_or_default();
        let mut mine = before.clone();
        f(&mut mine);
        // joined with what is stored: a field another device wrote and this
        // one has not read yet stays
        let json = |d: &core::Details| serde_json::to_vec(d).map_err(|e| e.to_string());
        let (name, before, mine) = (format!("{DETAILS}{album}"), json(&before)?, json(&mine)?);
        let wrote = b.update(&name, joined::details, &mut |now| match now {
            Some(now) => joined::details(Some(&before), now, &mine).map(Some).ok_or_else(|| format!("{name} does not read, so it is left as it is")),
            None => Ok(Some(mine.clone())),
        })?;
        let kept = serde_json::from_slice(&wrote.unwrap_or(mine)).map_err(|e| e.to_string())?;
        self.lib.details.insert(album.to_string(), kept);
        self.save()
    }

    /// The album of this name, made when there is none: an import's albums
    /// join those already here by name.
    pub fn album_named(&mut self, b: &dyn Blobs, name: &str, now: i64) -> Result<String, String> {
        if let Some((id, _)) = self.lib.albums.iter().find(|(_, a)| a.name == name) { return Ok(id.clone()); }
        let id = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
        self.album(b, &id, |l| l.album_new(&id, name, now))?;
        Ok(id)
    }

    pub fn trash_days(&self) -> u32 { self.lib.trash_days }

    pub fn set_trash_days(&mut self, b: &dyn Blobs, days: u32) -> Result<(), String> {
        Self::writable(b)?;
        self.lib.set_trash_days(days)?;
        b.put("photos/settings", &serde_json::to_vec(&Settings { trash_days: days }).map_err(|e| e.to_string())?)?;
        self.save()
    }

    /// Empty Trash (or what its time is up for). Each entry is read again
    /// from storage and leaves only if it is still in Trash there; its tiles
    /// leave their packs; its original is only marked, for `gc`.
    pub fn purge(&mut self, b: &dyn Blobs, now: i64, all: bool, open: bool) -> Result<usize, String> { self.purge_read(b, now, all, open, &|_| true).map(|(gone, _)| gone) }

    // the same of those alone whose entry and packs were `got`, as storage has
    // them now; and how many stay for want of that
    pub(crate) fn purge_read(&mut self, b: &dyn Blobs, now: i64, all: bool, open: bool, got: &dyn Fn(&str) -> bool) -> Result<(usize, usize), String> {
        Self::writable(b)?;
        self.refresh(b)?;
        // checked on each fresh entry below, not only on this view
        // those two approvals took between them are on their way back
        let back = commonty_photos_core::approval::lost(&self.lib);
        let (due, stay): (Vec<&Item>, Vec<&Item>) = self.lib.items.values().filter(|i| self.leaves(i, now, all, open) && !back.contains(&i.id)).partition(|i| self.purge_needs(i).iter().all(|n| got(n)));
        let (due, mut stay): (Vec<[u8; 32]>, usize) = (due.iter().map(|i| i.id).collect(), stay.len());
        let mut gone = Vec::new();
        for id in due {
            // as it is right now: changed since it was read, or with a copy
            // beside it, it stays
            let name = entry_name(&id);
            let there = b.list(&name)?;
            if there.is_empty() { continue; }
            if there.len() > 1 || !got(&name) { stay += 1; continue; }
            let Some(fresh) = b.get(&name).ok().and_then(|x| serde_json::from_slice::<Item>(&x).ok()) else { stay += 1; continue };
            if !self.leaves(&fresh, now, all, open) { self.lib.take(fresh); continue; }
            b.delete(&entry_name(&id))?;
            let _ = b.delete(&screen_name(&id));
            let _ = b.delete(&marks::name(&id));
            self.let_go(&screen_name(&id));
            let _ = b.delete(&half_name(&id));
            self.let_go(&half_name(&id));
            self.let_go(&head_name(&id));
            if let Some(i) = self.lib.drop_entry(&id) { gone.push(i); }
        }
        for a in self.lib.albums.values_mut() { a.items.retain(|x| !gone.iter().any(|g| g.id == *x)); }
        // mark originals nothing here refers to now; gc decides later
        let contents: Vec<String> = gone.iter().flat_map(commonty_photos_core::copies::contents).map(String::from).collect();
        for c in self.lib.unreferenced(&contents) {
            b.put(&mark(&c), now.to_string().as_bytes())?;
            self.seen_marks.insert(c, now);
        }
        // the purged photos' tiles leave their packs: their month's, and the
        // pack a tile went into before its photo was dated again
        let ids: BTreeSet<[u8; 32]> = gone.iter().map(|i| i.id).collect();
        for size in [Size::Grid, Size::Grid2x] {
            let mut months: BTreeSet<u32> = gone.iter().map(month_of).collect();
            for id in &ids {
                if let Some(m) = self.packs.at.get(&at_key(size, id)).and_then(|n| pack_month(n)) { months.insert(m); }
            }
            for month in &months {
                let names = self.packs.names.get(&format!("{}/{month}", size.name())).cloned().unwrap_or_default();
                let mut all = Vec::new();
                for n in &names {
                    let bytes = self.pack_bytes(b, n)?;
                    for (id, r) in pack::table(&bytes)? { if !ids.contains(&id) { all.push((id, bytes[r].to_vec())); } }
                }
                for id in &ids { self.packs.at.remove(&at_key(size, id)); }
                self.write_packs(b, size, *month, Vec::new(), 0, all)?;
            }
        }
        self.save()?;
        Ok((gone.len(), stay))
    }

    /// Free originals marked at least GRACE ago that no entry in storage
    /// refers to, read again from storage now. Anything unsure is kept: a
    /// mark that is too young by its date or by when this device first saw
    /// it, an entry that refers, clocks that disagree, any error.
    pub fn gc(&mut self, b: &dyn Blobs, now: i64) -> Result<usize, String> { self.gc_read(b, now, &|n| b.get(n).ok()) }

    // the same where a record can change again and again while it is read:
    // what `was` read of it in this pass will do, as an entry never refers to
    // another original than the one it was made with, but for a copy written
    // out (copies.rs): that one is marked only just before it does
    pub(crate) fn gc_read(&mut self, b: &dyn Blobs, now: i64, was: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<usize, String> {
        Self::writable(b)?;
        self.refresh(b)?;
        let mut referenced: BTreeSet<String> = self.lib.items.values().flat_map(commonty_photos_core::copies::contents).map(String::from).collect();
        let changed: BTreeSet<String> = self.changed_since(b)?.into_iter().collect();
        for name in &changed {
            let bytes = was(name);
            let read = bytes.as_deref().is_some_and(|x| if name.starts_with("photos/e/") {
                serde_json::from_slice::<Item>(x).map(|i| referenced.extend(commonty_photos_core::copies::contents(&i).map(String::from))).is_ok()
            } else { serde_json::from_slice::<core::Album>(x).is_ok() });
            // it may be the one that refers to a marked original
            if !read { return Err(format!("{name} could not be read, so nothing is freed")); }
        }
        // the same of any other not read, a pack or a copy
        if let Some(name) = self.unread.difference(&changed).next() { return Err(format!("{name} could not be read, so nothing is freed")); }
        let mut marks = Vec::new();
        for (name, _) in b.list("photos/gone/")? {
            let content = name.trim_start_matches("photos/gone/").to_string();
            let Ok(Ok(when)) = b.get(&name).map(|x| String::from_utf8_lossy(&x).parse::<i64>()) else { continue };
            marks.push((name, content, when));
        }
        // what was kept of the marks of photos another version deleted for good
        for (name, _) in b.list(marks::FOLDER)? {
            let Some(id) = fingerprint::parse(name.trim_start_matches(marks::FOLDER)) else { continue };
            if self.lib.get(&id).is_none() && b.list(&entry_name(&id))?.is_empty() { b.delete(&name)?; }
        }
        // a mark from this device's future: its clock or another's is wrong,
        // so this pass frees nothing at all
        let doubt = marks.iter().any(|(_, _, when)| *when > now.saturating_add(CLOCK_DOUBT));
        let listed: BTreeSet<String> = marks.iter().map(|(_, c, _)| c.clone()).collect();
        self.seen_marks.retain(|c, _| listed.contains(c));
        let mut freed = 0;
        for (name, content, when) in marks {
            let first = *self.seen_marks.entry(content.clone()).or_insert(now);
            if referenced.contains(&content) { b.delete(&name)?; self.seen_marks.remove(&content); continue; }
            if doubt || now.saturating_sub(when) < GRACE || now.saturating_sub(first) < GRACE { continue; }
            b.delete(&original(&content))?;
            b.delete(&name)?;
            self.seen_marks.remove(&content);
            freed += 1;
        }
        self.save()?;
        Ok(freed)
    }

    /// The freeing pass a device runs by itself, at most once a WEEK: Trash
    /// entries whose time is up leave (Hidden ones too; emptying by hand
    /// is what asks for Hidden), then `gc`. None when it is not due; a pass
    /// that fails is tried again next time.
    pub fn weekly(&mut self, b: &dyn Blobs, now: i64) -> Result<Option<Freed>, String> {
        if !self.weekly_due(now) { return Ok(None); }
        let left_trash = self.purge(b, now, false, false)?;
        let originals = self.gc(b, now)?;
        self.weekly_done(now)?;
        Ok(Some(Freed { left_trash, originals }))
    }

    pub fn is_empty(&self) -> bool { self.lib.items.is_empty() }
}

// what is noted of names no longer listed goes
fn only_listed<N: Ord, S>(noted: &mut BTreeMap<N, S>, listed: &[(N, S)]) {
    let there: BTreeSet<&N> = listed.iter().map(|(n, _)| n).collect();
    noted.retain(|n, _| there.contains(n));
}

#[cfg(test)]
mod tests;

fn read_json<T: serde::de::DeserializeOwned>(b: &dyn Blobs, name: &str) -> Result<T, String> {
    serde_json::from_slice(&b.get(name)?).map_err(|e| e.to_string())
}
