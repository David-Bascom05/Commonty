//! The library on a device: read from the records on it (facts.rs), and added
//! to by uploads, which make the renditions here and never lose an original
//! (photos.md, Duplicates).
//!
//! What a photo is, is in the person's records; its bytes, its pictures and
//! the packs of grid tiles are files in their storage. When an original may
//! go is letting.rs's.
use crate::cache::{Disk, Memory, Recent};
use crate::facts::{self, Edits, Facts, Leaves};
use crate::parts::{self, Part};
use crate::joined;
use crate::packs::Packs;
use commonty_photos_core::index::{self, Entry};
use commonty_photos_core::kept::{self, Kind};
use commonty_photos_core::library::{self as core, Item, Keep, Library, View};
use commonty_photos_core::pack::{self, Size, Tiles};
use commonty_photos_core::recipe::Recipe;
use commonty_photos_core::{dates, facts as known};
use commonty_photos_core::{exif, fingerprint, live, mp4, raw, takeout};
pub use commonty_storage_media::Blobs;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

pub mod collages;
mod here;
pub use here::Kept;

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
    pub facts: known::Facts,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    Entry { id: [u8; 32], shared: bool },
    Failed(String),
}

/// One of the library's parts, handed out in a moment to be read or written
/// down while the library goes on: changed meanwhile, it is copied first.
#[derive(Default)]
struct Shared<T>(Arc<T>);
impl<T> Clone for Shared<T> { fn clone(&self) -> Self { Shared(self.0.clone()) } }
impl<T> std::ops::Deref for Shared<T> { type Target = T; fn deref(&self) -> &T { &self.0 } }
impl<T: Clone> std::ops::DerefMut for Shared<T> { fn deref_mut(&mut self) -> &mut T { Arc::make_mut(&mut self.0) } }
impl<T> Shared<T> { fn is(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) } }

/// A part that is read when it is first asked for, or behind what is shown.
/// Whoever asks meanwhile waits for it.
struct Later<T> { read: Arc<dyn Fn() -> T + Send + Sync>, held: OnceLock<T> }
impl<T> Later<T> {
    fn of(read: impl Fn() -> T + Send + Sync + 'static) -> Shared<Later<T>> { Shared(Arc::new(Later { read: Arc::new(read), held: OnceLock::new() })) }
    fn ready(&self) -> bool { self.held.get().is_some() }
}
impl<T: Clone> Shared<Later<T>> {
    /// The same part with something else in it
    fn now(&self, held: T) -> Self { Shared(Arc::new(Later { read: self.read.clone(), held: held.into() })) }
}
impl<T: Send + Sync + 'static> Shared<Later<T>> {
    /// Reads it, where nobody has yet
    fn ahead(&self) -> Option<impl FnOnce() + Send + 'static> {
        let part = self.0.clone();
        (!self.ready()).then_some(move || { let _: &T = &part; })
    }
}
impl<T: Clone> Clone for Later<T> { fn clone(&self) -> Self { Later { read: self.read.clone(), held: T::clone(self).into() } } }
impl<T> std::ops::Deref for Later<T> { type Target = T; fn deref(&self) -> &T { self.held.get_or_init(|| (self.read)()) } }
impl<T> std::ops::DerefMut for Later<T> {
    fn deref_mut(&mut self) -> &mut T {
        let _: &T = self;
        self.held.get_mut().expect("read just now")
    }
}

/// Which pictures the packs hold, as it stands, to be written down (`keep`)
/// with the library let go.
pub struct Note { n: u64, packs: Shared<Later<Packs>>, disk: Arc<Disk>, written: Arc<Mutex<u64>> }

impl Note {
    pub fn keep(self) -> Result<(), String> {
        let mut written = self.written.lock().unwrap_or_else(|e| e.into_inner());
        // a later one is there
        if self.n <= *written { return Ok(()); }
        self.disk.put(PACKS, &self.packs.encode())?;
        *written = self.n;
        Ok(())
    }
}

/// The library as it was handed out (`Photos::look`), brought up to date from
/// the records and storage with the library let go; `Photos::take` puts it in
/// its place.
pub struct Look {
    was: (Shared<Later<facts::Read>>, Shared<Later<Packs>>),
    facts: Facts,
    lib: Shared<Later<facts::Read>>,
    packs: Shared<Later<Packs>>,
    // packs that changed, and those that do not read
    changed: Vec<String>,
    unread: BTreeSet<String>,
}

/// The question an edit waits for: what is stored now, and every edit there
/// the person has not seen.
#[derive(Debug, PartialEq)]
pub struct Asked {
    pub there: Option<Recipe>,
    pub unseen: Vec<Recipe>,
}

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
    pub(crate) facts: Facts,
    // what shows as one in the timeline (closed.rs)
    pub(crate) closed: crate::closed::Held,
    lib: Shared<Later<facts::Read>>,
    packs: Shared<Later<Packs>>,
    // counts what is written down (`Note`), over every copy: one of a change
    // that broke off is not used again
    notes: Arc<AtomicU64>,
    written: Arc<Mutex<u64>>,
    letting: Arc<Mutex<()>>,
    parts: Vec<Arc<dyn Part>>,
    unread: BTreeSet<String>,
}

// no map shows such a place
fn on_earth(p: &core::Place) -> bool { p.lat.is_finite() && p.lon.is_finite() }

const PACKS: &str = "photos/packs";
pub(crate) fn original(content: &str) -> String { format!("photos/o/{content}") }
// entries written in one change, well under what one change may hold
const MOST_TOGETHER: usize = 2000;
/// The file as it was added, from where `Photos::original_at` said.
pub fn read_original(b: &dyn Blobs, name: &str) -> Result<Vec<u8>, String> { kept::restore(&b.get(name)?, &CODECS) }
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
pub(crate) fn month_of(i: &Item) -> u32 { core::entry(i).month() }
/// The threads an upload's work (renditions, the lossless JPEG form) runs
/// on: a quarter of the machine, so an import never takes it from the
/// window.
pub fn import_pool() -> &'static rayon::ThreadPool {
    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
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
    item.set_facts(&known::Facts { with, ..given.facts.clone() });
    item.set_dates(&dates::Dates { file_only: given.taken.or(d.taken).or(m.created).is_none(), ..given.facts.dates.clone() });
    item.set_moment(&m.moment);
    Ok(Ready { name, shared: p.shared, item, grid: m.renditions.map(|r| (r.grid, r.grid2x)) })
}

impl Look {
    /// The records and storage as they are now.
    pub fn read(mut self, b: &dyn Blobs) -> Result<Look, String> {
        let mut unread = BTreeSet::new();
        let had = self.lib.turn;
        if had.is_none() || self.facts.turn().ok() != had { self.lib = self.lib.now(self.facts.library()?); }
        // which pictures each pack holds, from its table alone: a pack's
        // pictures are read when they are looked at (photos.md, Browsing)
        let listed = Photos::folded(b, "photos/p/", joined::pack)?;
        if !self.packs.stands(&listed) {
            let was = self.packs.clone();
            let mut all = Vec::new();
            for (name, stamp) in listed {
                match was.get(&name) {
                    Some(p) if p.stamp == stamp => all.push((name, p.clone())),
                    had => match Photos::pack_ids(b, &name) {
                        Ok(ids) => {
                            self.changed.push(name.clone());
                            all.push((name, crate::packs::Pack { stamp, ids: Arc::new(ids) }));
                        }
                        Err(e) => {
                            eprintln!("photos: {name} not read: {e}");
                            // as last seen, and asked again
                            if let Some(p) = had { all.push((name.clone(), p.clone())); }
                            unread.insert(name);
                        }
                    },
                }
            }
            self.packs = self.packs.now(Packs::of(all));
        }
        self.unread = unread;
        Ok(self)
    }
}

impl Photos {
    pub fn open(dir: &Path, key: [u8; 32], fp_key: [u8; 32], facts: Facts) -> Result<Photos, String> { Photos::open_with(dir, key, fp_key, RECENT, facts) }

    /// Opened with the recent cache's cap, in bytes (0 keeps none).
    pub fn open_with(dir: &Path, key: [u8; 32], fp_key: [u8; 32], recent: u64, facts: Facts) -> Result<Photos, String> {
        let disk = Arc::new(Disk::new(dir, key)?);
        facts.turn()?;
        // closed meanwhile (a lock): nothing is shown and, one thing unread,
        // nothing is let go; the next look reads it again
        let from = facts.clone();
        let lib = Later::of(move || from.library().unwrap_or_else(|e| facts::Read { lib: Library::default(), turn: None, unread: [format!("the library: {e}")].into() }));
        let from = disk.clone();
        let packs = Later::of(move || from.get(PACKS).and_then(|b| Packs::decode(&b)).unwrap_or_default());
        Ok(Photos { recent: Arc::new(Recent::new(dir, key, recent, crate::cache::PHOTOS)?), fetching: Arc::default(), turns: Arc::default(), tiles: Arc::new(Memory::new(MOST_TILES)), screens: Arc::new(Memory::new(MOST_SCREENS)), heads: Arc::new(Memory::new(MOST_HEADS)), turn: 0, gone: Arc::default(), fp_key, locals: Arc::new(Locals { disk: disk.clone(), turn: Mutex::new(()) }),
            closed: Arc::default(), lib, facts, packs, notes: Arc::default(), written: Arc::default(), letting: Arc::default(), parts: parts::all(), unread: BTreeSet::new(), disk })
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

    pub(crate) fn save(&mut self) -> Result<(), String> { self.note().keep() }

    /// The packs as they are now, for `Note::keep`.
    pub fn note(&mut self) -> Note { Note { n: self.notes.fetch_add(1, Relaxed) + 1, packs: self.packs.clone(), disk: self.disk.clone(), written: self.written.clone() } }

    pub fn library(&self) -> &Library { &self.lib }

    /// What reads the library for what is asked next, for the app to run
    /// behind what it shows (`Device::behind`); none once it was read
    pub fn library_ahead(&self) -> Option<impl FnOnce() + Send + 'static> { self.lib.ahead() }
    /// The same for which pictures the packs hold
    pub fn packs_ahead(&self) -> Option<impl FnOnce() + Send + 'static> { self.packs.ahead() }

    /// Entries and packs the last refresh could not read
    pub fn unread(&self) -> usize { self.unread_names().count() }
    /// Which: of a photo the first half of its id, of a photo's place in an
    /// album that record's, both 32 hex digits; of a pack its name in storage
    pub fn unread_names(&self) -> impl Iterator<Item = &String> { self.lib.unread.iter().chain(&self.unread) }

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

    /// The library as the records on this device have it by now, and every
    /// pack of grid tiles that changed. One that does not come, or does not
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
        let was = (self.lib.clone(), self.packs.clone());
        Look { lib: was.0.clone(), packs: was.1.clone(), was, facts: self.facts.clone(), changed: Vec::new(), unread: BTreeSet::new() }
    }

    /// Whether the packs are to be written down; none when the library changed
    /// since `look`, and nothing is taken: look again.
    pub fn take(&mut self, l: Look) -> Option<bool> {
        if !(self.lib.is(&l.was.0) && self.packs.is(&l.was.1)) { return None; }
        let new = !l.packs.is(&l.was.1);
        for name in &l.changed { self.let_go(name); }
        (self.lib, self.packs, self.unread) = (l.lib, l.packs, l.unread);
        Some(new)
    }

    // the entry ids a pack holds, read from its table
    fn pack_ids(b: &dyn Blobs, name: &str) -> Result<Vec<[u8; 32]>, String> {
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

    // an entry is written only once its original is there
    pub(crate) fn original_kept(b: &dyn Blobs, content: &str) -> Result<(), String> {
        let name = original(content);
        if b.list(&name)?.iter().any(|(n, _)| *n == name) { Ok(()) } else { Err("this photo's original is not stored".into()) }
    }

    // one entry as the records have it now
    pub(crate) fn again(&mut self, id: &[u8; 32]) -> Result<(), String> {
        match self.facts.read(|db| facts::one(db, id))? {
            Some(i) => self.lib.take(i),
            None => { self.lib.drop_entry(id); }
        }
        // what another device did came with the change, and is read next time
        self.lib.turn = None;
        Ok(())
    }

    /// Uploads added together, as an import adds them (`make`, `place`,
    /// `store`, `commit`); the library held throughout.
    pub fn add(&mut self, b: &dyn Blobs, files: Vec<Upload>, now: i64) -> Result<Vec<Added>, String> {
        let fp_key = self.fp_key;
        let made: Vec<Made> = import_pool().install(|| files.into_par_iter().map(|up| make(&fp_key, up)).collect());
        let mut out = Vec::new();
        let mut ready: Vec<Ready> = Vec::new();
        for mut m in made {
            // the same bytes as one not yet in the library: that one goes in
            // first, so this one is compared with it
            if ready.iter().any(|r| r.may_match(&m)) { out.extend(self.finish(b, std::mem::take(&mut ready), now)?); }
            match self.place(b, &mut m).and_then(|placed| store(b, m, placed)) {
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
    /// A file too large to hold whole (BIG and up), read twice through
    /// `open`: once for its fingerprint, hash and kind, once into storage.
    /// A video is kept streamable (`mp4::streamed`). It never shares
    /// another upload's bytes: a new copy is never a loss (photos.md,
    /// Duplicates).
    pub fn add_big(&mut self, b: &dyn Blobs, open: Opener, up: Upload, now: i64) -> Result<Added, String> {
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
        // one whose photos are all deleted for good is there and not in the
        // library: never leaned on, and never written over. What is there not
        // known, it goes nowhere
        let there: BTreeSet<String> = b.list(&original(&fingerprint::text(&m.fp)))?.into_iter().map(|(n, _)| n).collect();
        let taken = |key: &str| there.contains(&original(key));
        let place = match &original_bytes {
            Some(bytes) => self.lib.place_with(&m.fp, m.len, |content| Ok(kept::restore(&b.get(&original(content))?, &CODECS)? == *bytes), taken),
            None => self.lib.place_with(&m.fp, m.len, |_| Ok(false), taken),
        };
        let id: [u8; 32] = match m.up.given.id {
            Some(id) => id,
            None => commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?,
        };
        Ok(match place {
            Keep::Same(content) => Placed { content, shared: true, id },
            Keep::New(content) => Placed { content, shared: false, id },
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

    /// The file without which this entry is lost: its original. The pictures
    /// of it are made again from that. What is known of it is in the records,
    /// and on a box once `sent`.
    pub fn kept_in(&self, id: &[u8; 32]) -> Option<String> { self.lib.get(id).map(|i| original(&i.content)) }

    /// Whether every fact written here is on a box too.
    pub fn sent(&self) -> bool { self.facts.read(|db| db.store().is_ok() && db.not_on_boxes() == 0).unwrap_or(false) }

    /// Made uploads, stored, become entries: written together, their tiles
    /// into their months' packs. The library is held only for this.
    pub fn commit(&mut self, b: &dyn Blobs, ready: Vec<Ready>, now: i64) -> Result<Vec<Added>, String> {
        let mut out: Vec<Option<Added>> = Vec::new();
        let mut held = Vec::new();
        for r in ready {
            let Ready { name, shared, item, grid } = r;
            let item = Item { place: item.place.clone().filter(on_earth), ..item };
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
        // then the entries
        let (mut whole, mut parts) = (Vec::new(), Vec::new());
        for (at, name, shared, item, grid) in held {
            match grid.and_then(|_| blank.get(&month_of(&item))) {
                Some(e) => { self.lib.drop_entry(&item.id); out[at] = Some(Added::Failed(format!("{name}: {e}"))); }
                None => whole.push((at, name, shared, item)),
            }
        }
        while !whole.is_empty() { parts.push(whole.split_off(whole.len().saturating_sub(MOST_TOGETHER))); }
        for part in parts.into_iter().rev() {
            let wrote = self.facts.add(&part.iter().map(|p| &p.3).collect::<Vec<_>>());
            for (at, name, shared, item) in part {
                out[at] = Some(match wrote.clone().and_then(|()| self.again(&item.id)) {
                    Ok(()) => Added::Entry { id: item.id, shared },
                    Err(e) => { self.lib.drop_entry(&item.id); Added::Failed(format!("{name}: {e}")) }
                });
            }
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
        let prefix = format!("photos/p/{}/{month}-", size.name());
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
            self.pack_now(b, &name, &now)?;
        }
        Ok(())
    }

    // a pack as this device just wrote it, known here without reading it back
    fn pack_now(&mut self, b: &dyn Blobs, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.let_go(name);
        self.recent.put(name, bytes);
        let stamp = b.list(name)?.into_iter().find(|(n, _)| n == name).map(|(_, s)| s).unwrap_or_default();
        // its conflict copies are in it
        self.packs.folded(name);
        self.packs.set(name, stamp, pack::ids(bytes)?);
        Ok(())
    }

    // the tiles of photos deleted for good leave the packs they are in
    pub(crate) fn untiled(&mut self, b: &dyn Blobs, ids: &BTreeSet<[u8; 32]>) -> Result<(), String> {
        for size in [Size::Grid, Size::Grid2x] {
            for name in self.packs_with(size, ids) {
                let bytes = self.pack_bytes(b, &name)?;
                let left: Tiles = pack::tiles(&bytes)?.into_iter().filter(|(id, _)| !ids.contains(id)).collect();
                let stamp = self.packs.get(&name).map(|p| p.stamp.clone());
                if left.is_empty() {
                    b.delete(&name)?;
                    self.let_go(&name);
                    self.packs.drop(&name);
                    continue;
                }
                let mine = pack::build(&left.iter().map(|(id, t)| (*id, t.as_slice())).collect::<Vec<_>>());
                let (_, now) = b.change(&name, joined::pack, stamp.as_deref(), &bytes, &mine)?;
                self.pack_now(b, &name, &now)?;
            }
        }
        Ok(())
    }
    pub(crate) fn packs_with(&self, size: Size, ids: &BTreeSet<[u8; 32]>) -> BTreeSet<String> { ids.iter().filter_map(|i| self.packs.at(size, i)).map(str::to_string).collect() }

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

    /// The photos in Trash that go for good now: all of them (emptying it;
    /// those hidden only while Hidden is open), or those whose time is over.
    pub(crate) fn leaving(&self, now: i64, all: bool, open: bool) -> Result<Vec<Leaves>, String> {
        let trash: Vec<Leaves> = self.lib.items.values().filter_map(Leaves::of).collect();
        if all { return Ok(trash.into_iter().filter(|l| open || !l.hidden).collect()); }
        let over: BTreeSet<[u8; 32]> = crate::letting::over(&self.disk, trash.iter().map(|l| (l.id, l.since)), self.lib.trash_days, now)?.into_iter().collect();
        Ok(trash.into_iter().filter(|l| over.contains(&l.id)).collect())
    }

    /// Deleted for good, which is a fact of its own (photos-records.md);
    /// how many were. Their pictures are `tidy`'s, their originals `letting`'s.
    pub fn purge(&mut self, b: &dyn Blobs, now: i64, all: bool, open: bool) -> Result<usize, String> {
        let (due, was) = (self.leaving(now, all, open)?, self.library().clone());
        let stays = parts::stays(&self.parts, b, &was, &due.iter().map(|l| l.id).collect::<Vec<_>>())?;
        let gone = self.purged(due.into_iter().filter(|l| !stays.photos.contains(&l.id)).collect(), now)?;
        for p in &self.parts { p.gone(b, &was, self.library(), &gone); }
        stays.failed.map_or(Ok(gone.len()), Err)
    }

    // those of `due` that are still what was judged
    pub(crate) fn purged(&mut self, due: Vec<Leaves>, now: i64) -> Result<Vec<[u8; 32]>, String> {
        let gone = self.facts.delete(&due, now)?;
        self.without(&gone);
        Ok(gone)
    }
    fn without(&mut self, gone: &[[u8; 32]]) {
        let out: BTreeSet<&[u8; 32]> = gone.iter().collect();
        for id in gone { self.lib.drop_entry(id); }
        let held: Vec<String> = self.lib.albums.iter().filter(|(_, a)| a.items.iter().any(|i| out.contains(i))).map(|(k, _)| k.clone()).collect();
        for k in held { if let Some(a) = self.lib.albums.get_mut(&k) { a.items.retain(|i| !out.contains(i)); } }
        self.lib.turn = None;
    }

    /// The pictures of photos deleted for good leave storage, those a pass
    /// that broke off left too: they are made again from the original for one
    /// that is put back.
    pub fn tidy(&mut self, b: &dyn Blobs) -> Result<(), String> {
        let gone: BTreeSet<[u8; 32]> = self.facts.read(facts::gone)?.into_iter().collect();
        if gone.is_empty() { return Ok(()); }
        for (prefix, name) in [("photos/s/", screen_name as fn(&[u8; 32]) -> String), ("photos/h/", half_name)] {
            let there: BTreeSet<String> = b.list(prefix)?.into_iter().map(|(n, _)| n).collect();
            for n in gone.iter().map(name).filter(|n| there.contains(n)) { b.delete(&n)?; self.let_go(&n); }
        }
        self.untiled(b, &gone)?;
        self.save()
    }

    // the packs `tidy` takes tiles out of
    pub(crate) fn tidy_reads(&self) -> Result<Vec<String>, String> {
        let gone = self.facts.read(facts::gone)?.into_iter().collect();
        Ok([Size::Grid, Size::Grid2x].into_iter().flat_map(|s| self.packs_with(s, &gone)).collect())
    }

    /// The pass over the originals, run with the library let go.
    pub fn letting(&self) -> crate::letting::Letting { crate::letting::Letting { facts: self.facts.clone(), disk: self.disk.clone(), fp_key: self.fp_key, one: self.letting.clone(), unread: self.unread_names().next().cloned(), parts: self.parts.clone() } }
    /// Asks one more part of Photos what it needs (parts.rs).
    pub fn ask(&mut self, part: Arc<dyn Part>) { self.parts.push(part); }
    pub(crate) fn parts(&self) -> Vec<Arc<dyn Part>> { self.parts.clone() }

    /// Whether the records say anything of a photo, one deleted too: none do
    /// on a device that has not heard any other yet.
    pub fn begun(&self) -> Result<bool, String> { self.facts.read(|db| !db.list(&facts::ENTRIES, 1).is_empty()) }

    /// Whether a day has gone by since this device last went over Trash and
    /// the originals: what waits is watched from day to day.
    pub fn pass_due(&self, now: i64) -> bool {
        let last = self.locals.get("pass").ok().flatten().and_then(|b| String::from_utf8(b).ok()?.parse::<i64>().ok());
        last.is_none_or(|l| now < l || now - l >= 86_400)
    }
    pub fn pass_done(&self, now: i64) -> Result<(), String> { self.locals.put("pass", now.to_string().as_bytes()) }

    /// Photos with no picture at all whose original a picture is made from
    /// here: one put back after it was deleted for good (`add_frame`).
    pub fn unpictured(&self, b: &dyn Blobs) -> Result<Vec<[u8; 32]>, String> {
        let drawn = ["jpeg", "png", "gif", "webp"];
        let without: Vec<&Item> = self.lib.items.values().filter(|i| i.trashed.is_none() && drawn.contains(&i.kind.as_str()) && !self.has_tile(&i.id)).collect();
        if without.is_empty() || self.unread() > 0 { return Ok(Vec::new()); }
        let screens: BTreeSet<String> = b.list("photos/s/")?.into_iter().map(|(n, _)| n).collect();
        let there: BTreeSet<String> = b.list("photos/o/")?.into_iter().map(|(n, _)| n).collect();
        Ok(without.into_iter().filter(|i| !screens.contains(&screen_name(&i.id)) && there.contains(&original(&i.content))).map(|i| i.id).collect())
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
        self.change_own(b, id, now, |l| { l.items.get_mut(id).ok_or("no such photo")?.set_moment(m); Ok(()) })?;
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
        if without.is_empty() || self.unread() > 0 { return Ok(Vec::new()); }
        let screens: BTreeSet<String> = b.list("photos/s/")?.into_iter().map(|(n, _)| n).collect();
        Ok(without.into_iter().filter(|id| screens.contains(&screen_name(id))).collect())
    }

    /// The grid pictures of an `undrawn` photo, made with no library held
    /// from its stored screen picture (upright already), into its month.
    pub fn draw_again(&mut self, b: &dyn Blobs, id: &[u8; 32], r: &commonty_photos_render::Renditions) -> Result<(), String> {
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
    pub(crate) fn packed(&self, size: Size, id: &[u8; 32]) -> bool { self.packs.at(size, id).is_some() }

    /// Whether the grid has a picture for this entry: none for what this
    /// device cannot draw (a video, HEIC, a file too large to read whole).
    pub fn has_tile(&self, id: &[u8; 32]) -> bool { self.packs.at(Size::Grid, id).is_some() }

    /// The packs of the grid's pictures, each with its stamp and which photos
    /// it holds of those shown while Hidden is locked: what a glance is kept
    /// of (photos_glance.rs).
    pub fn grid_packs(&self) -> BTreeMap<String, (String, BTreeSet<[u8; 32]>)> {
        let mut out: BTreeMap<String, (String, BTreeSet<[u8; 32]>)> = BTreeMap::new();
        for i in self.lib.items.values().filter(|i| !i.hidden && self.shown(i, false)) {
            let Some(name) = self.packs.at(Size::Grid, &i.id) else { continue };
            out.entry(name.to_string()).or_insert_with(|| (self.packs.get(name).map(|p| p.stamp.clone()).unwrap_or_default(), BTreeSet::new())).1.insert(i.id);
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
        self.packs.at(size, id).is_some_and(|n| self.tiles.has(n) || self.recent.has(n))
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
                let name = self.packs.at(size, id).ok_or("no tile for that photo")?;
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
        if item.edits.is_some() { return Err("its film would show what the edits leave out".into()); }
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
        for name in self.packs.named(size, month) {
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
    fn visible(&self, view: View, open: bool) -> impl Iterator<Item = &Item> {
        let shut = matches!(view, View::Hidden | View::HiddenTrash) && !open;
        let of_view = move |i: &Item| !shut && view.holds(i.hidden, i.favourite, i.trashed.is_some(), i.archived()) && self.shown(i, open) && self.lib.lead(i).is_none();
        let as_one = (view == View::Timeline).then(|| self.closed()).filter(|c| !c.is_empty());
        self.lib.items.values().filter(move |i| of_view(i) && as_one.as_ref().is_none_or(|c| crate::closed::alone(c, &i.id, |top| self.lib.get(top).is_some_and(of_view))))
    }

    /// The first screen: how many photos stand under each heading and day, in
    /// the grid's order, and the newest month's photos. Answered
    /// from the records alone while the library is not read yet, which the app
    /// then has read behind it (`library_ahead`)
    pub fn first(&self, view: View, open: bool) -> Result<facts::First, String> {
        if !self.lib.ready() { return self.facts.first(view, open, || self.closed()); }
        let stand = facts::stands(self.listed(view, open).into_iter().filter_map(|(_, id)| self.lib.get(&id)).map(facts::stands_at));
        let newest = stand.first().map_or(Vec::new(), |((m, _), _)| self.month(view, *m, open));
        let newest: Vec<Item> = newest.iter().filter_map(|e| self.lib.get(&e.id).cloned()).collect();
        let grouped = view == View::Timeline && !stand.is_empty();
        let shows_for = newest.iter().filter(|_| grouped).filter_map(|i| Some((i.id, self.shows_for(&i.id)?))).collect();
        let plays = self.lib.moving();
        let moving = newest.iter().map(|i| i.id).filter(|i| plays.contains(i)).collect();
        Ok(facts::First { moving, under: if grouped { self.under() } else { BTreeMap::new() }, stand, newest, shows_for })
    }

    /// Newest month first
    pub fn summary(&self, view: View, open: bool) -> Vec<index::Count> {
        let mut months: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for i in self.visible(view, open) { *months.entry((dates::rank(month_of(i)), month_of(i))).or_default() += 1; }
        months.into_iter().rev().map(|((_, month), count)| index::Count { month, count }).collect()
    }

    pub fn month(&self, view: View, month: u32, open: bool) -> Vec<Entry> {
        let mut out: Vec<Entry> = self.visible(view, open).filter(|i| month_of(i) == month).map(core::entry).collect();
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
        let mut all: Vec<Entry> = self.visible(view, open).map(core::entry).collect();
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

    /// Change one entry: what `f` changes of it is written, and nothing else.
    pub fn change(&mut self, _b: &dyn Blobs, id: &[u8; 32], _now: i64, f: impl FnOnce(&mut Library) -> Result<(), String>) -> Result<(), String> { self.change_by(id, false, f) }

    /// The same where it is no person's doing (an import, a file read again):
    /// it does not count as a person's change (`Item::untouched`).
    pub fn change_own(&mut self, _b: &dyn Blobs, id: &[u8; 32], _now: i64, f: impl FnOnce(&mut Library) -> Result<(), String>) -> Result<(), String> { self.change_by(id, true, f) }

    fn change_by(&mut self, id: &[u8; 32], own: bool, f: impl FnOnce(&mut Library) -> Result<(), String>) -> Result<(), String> {
        let before = self.lib.get(id).cloned().ok_or("no such photo")?;
        let wrote = f(&mut self.lib).and_then(|()| {
            let mut mine = self.lib.get(id).cloned().ok_or("no such photo")?;
            mine.place = mine.place.filter(on_earth);
            if !own && mine != before { mine.touch(); }
            self.facts.change(&before, &mine)
        });
        // not written, it is as it was
        if wrote.is_err() { self.lib.take(before); }
        wrote.and(self.again(id))
    }

    /// Save an edit made over `over`, by someone who was shown every edit in
    /// `seen`. When what is stored by now holds another, saved by another
    /// device or put aside, nothing is saved and that is the answer: the
    /// person is asked. `instead`: such edits, once this one was chosen over
    /// them; they stay beside it.
    #[allow(clippy::too_many_arguments)]
    pub fn edit_over(&mut self, _b: &dyn Blobs, id: &[u8; 32], _now: i64, recipe: Option<Recipe>, over: Option<Recipe>, seen: &[Recipe], instead: &[Recipe]) -> Result<Option<Asked>, String> {
        let some = |r: Option<Recipe>| r.filter(|r| !r.is_empty());
        let (recipe, over) = (some(recipe), some(over));
        let seen: Vec<Recipe> = seen.iter().chain(&over).chain(&recipe).cloned().collect();
        let asked = self.save_edit(id, recipe.as_ref(), Some(over.as_ref()), &seen, instead)?;
        Ok(asked.map(|has| Asked { unseen: has.unseen(&seen), there: has.edits }))
    }

    /// Save an edit, or none, over whatever is there.
    pub fn edit(&mut self, _b: &dyn Blobs, id: &[u8; 32], _now: i64, recipe: Option<Recipe>) -> Result<(), String> {
        let seen = self.edits(id)?.unseen(&[]);
        self.save_edit(id, recipe.filter(|r| !r.is_empty()).as_ref(), None, &seen, &[]).map(drop)
    }

    fn save_edit(&mut self, id: &[u8; 32], to: Option<&Recipe>, over: Option<Option<&Recipe>>, seen: &[Recipe], instead: &[Recipe]) -> Result<Option<Edits>, String> {
        self.lib.get(id).ok_or("no such photo")?;
        if let Some(r) = to { r.check()?; }
        let asked = self.facts.save_edit(id, to, over, seen, instead)?;
        self.again(id)?;
        Ok(asked)
    }

    /// A photo's edits whole: what is saved, and what another device saved
    /// that it took the place of. An error, where they do not read: never as
    /// if there were none.
    pub fn edits(&self, id: &[u8; 32]) -> Result<Edits, String> {
        self.lib.get(id).ok_or("no such photo")?;
        self.facts.edits(id)
    }

    /// An album made, changed or removed: two devices' changes to one are both
    /// kept, and nothing of a photo is touched.
    pub fn album(&mut self, _b: &dyn Blobs, album: &str, f: impl FnOnce(&mut Library) -> Result<(), String>) -> Result<(), String> {
        let before = self.lib.albums.get(album).cloned();
        let wrote = f(&mut self.lib).and_then(|()| self.facts.album(album, before.as_ref(), self.lib.albums.get(album)));
        self.lib.turn = None;
        // what is shown is what is stored: a change not written is taken back
        if wrote.is_err() {
            match before {
                Some(a) => { self.lib.albums.insert(album.to_string(), a); }
                None => { self.lib.albums.remove(album); }
            }
        }
        if !self.lib.albums.contains_key(album) { self.lib.details.remove(album); }
        wrote
    }

    /// An album and its details as the records have them now.
    pub fn album_kept(&self, album: &str) -> Result<Option<(core::Album, core::Details)>, String> {
        let of = |l: &Library| l.albums.get(album).map(|a| (a.clone(), l.details.get(album).cloned().unwrap_or_default()));
        Ok(if Some(self.facts.turn()?) == self.lib.turn { of(&self.lib) } else { of(&self.facts.library()?.lib) })
    }

    /// An album deleted a moment ago, back as it was, with what other devices
    /// did to it since.
    pub fn album_restore(&mut self, _b: &dyn Blobs, album: &str) -> Result<(), String> {
        self.facts.album_back(album)?;
        self.again_all()
    }

    fn again_all(&mut self) -> Result<(), String> {
        self.lib = self.lib.now(self.facts.library()?);
        Ok(())
    }

    /// An album's description, cover and kind of order.
    pub fn album_details(&mut self, _b: &dyn Blobs, album: &str, f: impl FnOnce(&mut core::Details)) -> Result<(), String> {
        if !self.lib.albums.contains_key(album) { return Err("no such album".into()); }
        let before = self.lib.details.get(album).cloned().unwrap_or_default();
        let mut mine = before.clone();
        f(&mut mine);
        self.facts.album_details(album, &before, &mine)?;
        self.lib.turn = None;
        self.lib.details.insert(album.to_string(), mine);
        Ok(())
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

    pub fn set_trash_days(&mut self, _b: &dyn Blobs, days: u32) -> Result<(), String> {
        let was = self.lib.trash_days;
        self.lib.set_trash_days(days)?;
        self.lib.turn = None;
        self.facts.set_trash_days(days).inspect_err(|_| self.lib.trash_days = was)
    }

    pub fn is_empty(&self) -> bool { self.lib.items.is_empty() }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod speed;
