//! Movies on a device (docs/design/movies.md). A library lives in its
//! space's storage under "movies/"; this device keeps a sealed copy of its
//! index, details and pictures, and the opening seconds of the videos most
//! likely to play next, so the library draws and a title starts without the
//! network (Instant). Each person's progress lives in their own storage
//! (`Mine`), never in the library's.
//!
//! In the library's storage:
//!   movies/t/<id>         a title (library::Title, JSON)
//!   movies/v/<id>         a video entry (library::Video, JSON)
//!   movies/m/<title>      what TMDB said (meta::Details, JSON)
//!   movies/art/<name>     a picture, at the size it is drawn (JPEG)
//!   movies/o/<content>    an original, kept as it came behind a header
//!   movies/trash          Trash's days
//!   movies/marks          files nothing refers to, and since when
//! Every device writes these: a change reads the record fresh, conflict
//! copies joined (`record`), and writes over what it read.
//! In the person's own storage:
//!   movies/p/<space>/<title>  their record of it (progress::Record)
use commonty_movies_core::library::{self, Kind, Library, Title, Video};
use commonty_movies_core::meta::{self, Details};
use commonty_movies_core::name::Parsed;
use commonty_movies_core::progress::{self, Place, Record, Records};
use commonty_storage_media::cache::{self, Disk, Memory, Recent};
pub use commonty_storage_media::Blobs;
use commonty_storage_media::{fingerprint, kept, CLOCK_DOUBT, GRACE};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

mod record;

/// How much of a video plays from this device before the network is
/// needed, from its start or from where it stopped.
pub const OPENING: u64 = 24 << 20;
/// The most of a video one read returns; the player asks again for more.
pub const MOST_READ: u64 = 4 << 20;
/// How old this device's view of storage may be when it writes.
pub const LAG: i64 = 86_400;
pub const TRASH_DAYS: u32 = 30;

/// The person's own storage: progress, ratings and their list go only here.
pub struct Mine<'a>(pub &'a dyn Blobs);

fn title_name(id: &str) -> String { format!("movies/t/{id}") }
fn video_name(id: &str) -> String { format!("movies/v/{id}") }
fn subtitle_name(video: &str, n: usize) -> String { format!("movies/s/{video}/{n}") }

// a stored original by range, past its kept header
struct StoredFile<'a> { b: &'a dyn Blobs, name: String, size: u64 }
impl commonty_movies_core::probe::At for StoredFile<'_> {
    fn size(&self) -> u64 { self.size }
    fn read_at(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        let len = (len as u64).min(self.size.saturating_sub(at));
        if len == 0 { return Some(Vec::new()); }
        self.b.get_range(&self.name, kept::HEAD as u64 + at, len).ok()
    }
}
fn details_name(id: &str) -> String { format!("movies/m/{id}") }
pub fn art_name(name: &str) -> String { format!("movies/art/{name}") }
fn original(content: &str) -> String { format!("movies/o/{content}") }
fn head_name(id: &str, from: u64) -> String { format!("movies/h/{id}-{from}") }
const STATE: &str = "movies/state";
const TRASH: &str = "movies/trash";
// originals and subtitles waiting to be freed, and since when
const MARKS: &str = "movies/marks";
// files written for a video that may never get its entry. Not in MARKS: an app
// before this one deletes what is marked there, and fails on a file never written
const ADDING: &str = "movies/adding";
// the person's own library, as `space`
const ME: &str = "me";

/// What `Movies::read_unadded` reads.
pub struct Unadded { notes: BTreeMap<String, i64>, entries: Vec<(String, String)> }

/// Names with their notes' times: what may be deleted, and what has an entry.
#[derive(Default)]
pub struct Due { gone: BTreeMap<String, i64>, used: BTreeMap<String, i64> }

// the records under `prefix` with any conflict copy joined into its record,
// and whether every copy was. A copy that cannot be joined is left
fn folded(b: &dyn Blobs, prefix: &str, join: commonty_storage::merged::Join) -> (Result<Vec<(String, String)>, String>, bool) {
    let listed = match b.list(prefix) {
        Ok(l) => l,
        Err(e) => return (Err(e), false),
    };
    let copies: std::collections::BTreeSet<&str> = listed.iter().filter_map(|(n, _)| n.split_once(" (conflict from ").map(|p| p.0)).collect();
    if copies.is_empty() { return (Ok(listed), true); }
    let mut whole = true;
    for name in copies {
        if let Err(e) = b.update(name, join, &mut |_| Ok(None)) {
            eprintln!("movies: {name} left as it is: {e}");
            whole = false;
        }
    }
    (b.list(prefix), whole)
}

fn random_id() -> Result<String, String> {
    Ok(hex_of(&commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?))
}
fn hex_of(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
fn ok_name(n: &str) -> bool { progress::ok_id(n) }

#[derive(Default, Serialize, Deserialize)]
struct Local {
    lib: Library,
    details: BTreeMap<String, Details>,
    records: Records,
    // titles whose place was kept here and not yet sent to the person's own storage
    #[serde(default)]
    unsent: std::collections::BTreeSet<String>,
    // each object's stamp when last read
    stamps: BTreeMap<String, String>,
    // keyed fingerprints of originals, for adding the same bytes once
    #[serde(default)]
    prints: BTreeMap<String, String>,
    #[serde(default)]
    trash_days: Option<u32>,
    #[serde(default)]
    prefs: Prefs,
    #[serde(default)]
    downloads: BTreeMap<String, Download>,
    // when this device first saw each mark, by its own clock: the wait to
    // free a file is on this clock too (photos' library.rs)
    #[serde(default)]
    marked: BTreeMap<String, i64>,
    // the same for the notes of adds (ADDING)
    #[serde(default)]
    noted: BTreeMap<String, i64>,
}

/// A video kept on this device for watching offline (movies.md, Downloads),
/// in parts sealed under the device's own key as the rest of its cache.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Download {
    /// when it was asked for
    pub at: i64,
    /// the stored object it is a copy of (the original, or the
    /// phone-friendly copy) and that object's video length
    pub content: String,
    pub size: u64,
    /// every part is here
    pub done: bool,
}

/// A download's part: bytes of the video, sealed alone.
pub const PART: u64 = 4 << 20;
fn part_name(video: &str, i: u64) -> String { format!("movies/d/{video}-{i}") }

/// What a person chose for subtitles, kept in their own storage, the same
/// on every device and in every library (movies.md, Subtitles).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prefs {
    /// the language shown, none for off
    #[serde(default)]
    pub language: String,
    /// "small", "medium" or "large"
    #[serde(default)]
    pub size: String,
    /// a download watched to the end goes, and the next episodes come
    #[serde(default)]
    pub auto_remove: bool,
    /// how many episodes ahead are kept downloaded with auto_remove
    #[serde(default)]
    pub ahead: u8,
    /// posters and details are asked of TMDB (Settings, Movies); on unless turned off
    #[serde(default = "on")]
    pub lookup: bool,
    /// the player's sound, 0 to 100, and whether it is muted
    #[serde(default = "full")]
    pub volume: u8,
    #[serde(default)]
    pub muted: bool,
}

fn full() -> u8 { 100 }

fn on() -> bool { true }

impl Default for Prefs {
    fn default() -> Prefs { Prefs { language: String::new(), size: String::new(), auto_remove: false, ahead: 0, lookup: true, volume: 100, muted: false } }
}

const PREFS: &str = "movies/prefs";
/// What the recent cache keeps by default (Settings, Keep recently viewed).
pub const RECENT: u64 = 200 << 20;

pub struct Movies {
    disk: Disk,
    // pictures and videos' opening bytes viewed lately, within the person's
    // cap (Settings, Keep recently viewed); downloads, which the person
    // chose to keep, are the library's own (`disk`)
    recent: Recent,
    art: Memory,
    heads: Memory,
    fp_key: [u8; 32],
    /// the library's space ("me" for the person's own)
    space: String,
    local: Local,
    // counts every change made here, so a refresh read without the
    // library held knows whether it is still the latest word
    changes: AtomicU64,
    // what the last refresh could not read
    unread: std::collections::BTreeSet<String>,
    // objects this device freed since a refresh last took in all it read: an older read of storage
    // that still lists them is not brought back by `apply_over`
    freed: std::collections::BTreeSet<String>,
}

/// What `refresh` read from storage, without the library held: listed
/// objects not seen before, and the person's own records.
pub struct Fetched {
    from: Snapshot,
    lists: Vec<(u8, Vec<(String, String)>)>,
    got: BTreeMap<String, Vec<u8>>,
    trash: Option<Vec<u8>>,
    prefs: Option<Prefs>,
    records: Vec<(String, String, Vec<u8>)>,
    failed: Vec<String>,
}

/// What a refresh starts from: the stamps this device has read, and how
/// many changes it had made then.
#[derive(Clone)]
pub struct Snapshot { stamps: BTreeMap<String, String>, changes: u64, space: String }

/// Opening bytes to read from storage: the object, from where, how much.
pub struct Opening { head: String, pub object: String, pub at: u64, pub len: u64 }

/// Where a range of a video comes from: this device, or storage.
pub enum Range {
    Here(Vec<u8>, u64),
    Stored { name: String, at: u64, len: u64, total: u64 },
}

/// A file to add, as the Import screen settled it.
pub struct Adding {
    pub name: String,
    pub size: u64,
    pub parsed: Parsed,
    pub kind: Kind,
    /// the title's name and year as shown on the screen
    pub title: String,
    pub year: Option<u32>,
    pub container: String,
    pub tracks: Vec<library::Track>,
    pub duration_ms: u64,
    /// subtitles that came with it or in it, as WebVTT: language and text
    pub subtitles: Vec<(String, String)>,
}

impl Movies {
    pub fn open(dir: &Path, key: [u8; 32], fp_key: [u8; 32], space: &str) -> Result<Movies, String> { Movies::open_with(dir, key, fp_key, space, RECENT) }

    /// Opened with the recent cache's cap, in bytes (0 keeps none).
    pub fn open_with(dir: &Path, key: [u8; 32], fp_key: [u8; 32], space: &str, recent: u64) -> Result<Movies, String> {
        if !ok_name(space) { return Err("not a space".into()); }
        let disk = Disk::new(dir, key)?;
        let local: Local = disk.get(STATE).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let recent = Recent::new(dir, key, recent, cache::MOVIES)?;
        Ok(Movies { disk, recent, art: Memory::new(64 << 20), heads: Memory::new(64 << 20), fp_key, space: space.to_string(), local, changes: AtomicU64::new(0), unread: Default::default(), freed: Default::default() })
    }

    /// The recent cache's cap changed: what is past it goes now.
    pub fn set_recent(&self, bytes: u64) { self.recent.set_cap(bytes); }
    /// This version opened the library and answered: what an older one
    /// kept here may now go, within the cap (photos' cache.rs, Recent).
    pub fn settle(&self) { self.recent.settle(); }
    /// Who says a picture's other copy is on the boxes.
    pub fn set_safe(&self, safe: cache::Safe) { self.recent.set_safe(safe); }
    /// What the recent cache holds on disk now, in bytes.
    pub fn recent_bytes(&self) -> u64 { self.recent.bytes() }

    /// Every file a read kept on the disk now (they are written behind it).
    pub fn flush_kept(&self) { self.recent.flush() }

    fn save(&self) -> Result<(), String> {
        self.changes.fetch_add(1, Ordering::SeqCst);
        self.disk.put(STATE, &serde_json::to_vec(&self.local).map_err(|e| e.to_string())?)
    }

    pub fn library(&self) -> &Library { &self.local.lib }
    pub fn details(&self, title: &str) -> Option<&Details> { self.local.details.get(title) }
    pub fn records(&self) -> &Records { &self.local.records }
    pub fn trash_days(&self) -> u32 { self.local.trash_days.unwrap_or(TRASH_DAYS) }

    fn writable(b: &dyn Blobs) -> Result<(), String> {
        match b.age() {
            Some(a) if a <= LAG => Ok(()),
            _ => Err("Movies is catching up with your other devices; try again in a moment".into()),
        }
    }

    /// Take the library from storage (what changed since this device last
    /// looked), and the person's own records of it from theirs.
    /// Entries the last refresh could not read: tried again at the next one
    pub fn unread(&self) -> usize { self.unread.len() }

    pub fn refresh(&mut self, b: &dyn Blobs, mine: &Mine) -> Result<(), String> {
        let f = Self::fetch(self.snapshot(), b, mine)?;
        if let Some(f) = self.apply(f)? { self.apply_over(f)?; }
        self.send_unsent(mine)?;
        Ok(())
    }

    /// Where a refresh read without the library held starts from.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot { stamps: self.local.stamps.clone(), changes: self.changes.load(Ordering::SeqCst), space: self.space.clone() }
    }

    /// What changed in storage since `from`, read with nothing held: the
    /// pictures and the player go on reading the library meanwhile.
    pub fn fetch(from: Snapshot, b: &dyn Blobs, mine: &Mine) -> Result<Fetched, String> {
        let mut lists = Vec::new();
        let mut got = BTreeMap::new();
        // entries that did not come: the rest are read, these tried again next time
        let mut failed = Vec::new();
        for (prefix, kind) in [("movies/t/", 0u8), ("movies/v/", 1), ("movies/m/", 2)] {
            let listed = folded(b, prefix, record::join).0?;
            for (name, stamp) in &listed {
                if !ok_name(&name[prefix.len()..]) || from.stamps.get(name) == Some(stamp) { continue; }
                match b.get(name) {
                    Ok(bytes) => { got.insert(name.clone(), bytes); }
                    Err(e) => { eprintln!("movies: {name} not read: {e}"); failed.push(name.clone()); }
                }
            }
            lists.push((kind, listed));
        }
        let trash = b.get(TRASH).ok();
        let prefs = mine.0.get(PREFS).ok().and_then(|b| serde_json::from_slice::<Prefs>(&b).ok());
        let prefix = progress::Personal::prefix(&from.space).ok_or("not a space")?;
        let mut records = Vec::new();
        for (name, stamp) in folded(mine.0, &prefix, record::join_progress).0? {
            if !ok_name(&name[prefix.len()..]) || from.stamps.get(&name) == Some(&stamp) { continue; }
            match mine.0.get(&name) {
                Ok(bytes) => records.push((name.clone(), stamp, bytes)),
                Err(e) => { eprintln!("movies: {name} not read: {e}"); failed.push(name.clone()); }
            }
        }
        Ok(Fetched { from, lists, got, trash, prefs, records, failed })
    }

    /// What `fetch` read, taken in: None. When this device changed the
    /// library since, nothing is taken and what was read is given back: the
    /// caller reads again, or goes over it with `apply_over`.
    pub fn apply(&mut self, f: Fetched) -> Result<Option<Fetched>, String> {
        if f.from.changes != self.changes.load(Ordering::SeqCst) || f.from.space != self.space { return Ok(Some(f)); }
        self.freed.clear();
        let mut unread: std::collections::BTreeSet<String> = f.failed.into_iter().collect();
        for (kind, listed) in f.lists {
            let prefix = ["movies/t/", "movies/v/", "movies/m/"][usize::from(kind)];
            let mut seen = std::collections::BTreeSet::new();
            for (name, stamp) in listed {
                let id = name[prefix.len()..].to_string();
                if !ok_name(&id) { continue; }
                seen.insert(id.clone());
                let Some(bytes) = f.got.get(&name) else { continue };
                let read = match kind {
                    0 => serde_json::from_slice::<Title>(bytes).ok().filter(|t| t.id == id).map(|t| self.local.lib.titles.insert(id, t)).is_some(),
                    1 => serde_json::from_slice::<Video>(bytes).ok().filter(|v| v.id == id).map(|v| self.local.lib.videos.insert(id, v)).is_some(),
                    _ => serde_json::from_slice::<Details>(bytes).ok().map(|d| self.local.details.insert(id, d)).is_some(),
                };
                // one that does not read as its record is looked at again
                if read { self.local.stamps.insert(name, stamp); } else { unread.insert(name); }
            }
            // gone from storage: gone here
            match kind {
                0 => self.local.lib.titles.retain(|k, _| seen.contains(k)),
                1 => self.local.lib.videos.retain(|k, _| seen.contains(k)),
                _ => self.local.details.retain(|k, _| seen.contains(k)),
            }
        }
        if let Some(t) = f.trash { self.local.trash_days = serde_json::from_slice(&t).ok(); }
        if let Some(p) = f.prefs { self.local.prefs = p; }
        let prefix = progress::Personal::prefix(&self.space).ok_or("not a space")?;
        for (name, stamp, bytes) in f.records {
            let Ok(r) = serde_json::from_slice::<Record>(&bytes) else {
                unread.insert(name);
                continue;
            };
            let title = name[prefix.len()..].to_string();
            let merged = match self.local.records.get(&title) { Some(here) => here.merge(&r), None => r };
            self.local.records.insert(title, merged);
            self.local.stamps.insert(name, stamp);
        }
        self.unread = unread;
        self.save()?;
        Ok(None)
    }

    /// What `fetch` read, gone over once more where this device changed the
    /// library since, with nothing asked of storage: what another device
    /// added is taken in; what this device has (it may have changed it), what
    /// it freed, and anything that only a full read can say (what is gone
    /// from storage, the trash days, the preferences) is left to the next
    /// refresh, which reads those entries again. Nothing of the change is lost.
    pub fn apply_over(&mut self, f: Fetched) -> Result<(), String> {
        if f.from.space != self.space { return Ok(()); }
        let mut unread: std::collections::BTreeSet<String> = self.unread.iter().cloned().chain(f.failed).collect();
        for (kind, listed) in f.lists {
            let prefix = ["movies/t/", "movies/v/", "movies/m/"][usize::from(kind)];
            for (name, stamp) in listed {
                let id = name[prefix.len()..].to_string();
                if !ok_name(&id) || self.freed.contains(&name) { continue; }
                let Some(bytes) = f.got.get(&name) else { continue };
                let new = match kind {
                    0 => !self.local.lib.titles.contains_key(&id),
                    1 => !self.local.lib.videos.contains_key(&id),
                    _ => !self.local.details.contains_key(&id),
                };
                if !new { continue; }
                let read = match kind {
                    0 => serde_json::from_slice::<Title>(bytes).ok().filter(|t| t.id == id).map(|t| self.local.lib.titles.insert(id, t)).is_some(),
                    1 => serde_json::from_slice::<Video>(bytes).ok().filter(|v| v.id == id).map(|v| self.local.lib.videos.insert(id, v)).is_some(),
                    _ => serde_json::from_slice::<Details>(bytes).ok().map(|d| self.local.details.insert(id, d)).is_some(),
                };
                if read { self.local.stamps.insert(name, stamp); } else { unread.insert(name); }
            }
        }
        // the person's own records merge, whichever was written last
        let prefix = progress::Personal::prefix(&self.space).ok_or("not a space")?;
        for (name, stamp, bytes) in f.records {
            let Ok(r) = serde_json::from_slice::<Record>(&bytes) else { unread.insert(name); continue };
            let title = name[prefix.len()..].to_string();
            let merged = match self.local.records.get(&title) { Some(here) => here.merge(&r), None => r };
            self.local.records.insert(title, merged);
            self.local.stamps.insert(name, stamp);
        }
        self.unread = unread;
        self.save()
    }

    fn put_json<T: Serialize>(b: &dyn Blobs, name: &str, v: &T) -> Result<(), String> {
        b.put(name, &serde_json::to_vec(v).map_err(|e| e.to_string())?)
    }

    /// A title for a file being added: the library's of the same kind and
    /// name, else a new one.
    pub fn title_for(&mut self, b: &dyn Blobs, kind: Kind, name: &str, year: Option<u32>, now: i64) -> Result<String, String> {
        Self::writable(b)?;
        let p = Parsed { title: name.to_string(), year, ..Default::default() };
        if let Some(t) = self.local.lib.find_title(kind, &p) { return Ok(t.id.clone()); }
        let id = random_id()?;
        let t = Title { id: id.clone(), kind, name: name.to_string(), year, tmdb: None, unmatched: false, added: now, main: None, still: None, trashed: None };
        Self::put_json(b, &title_name(&id), &t)?;
        self.local.lib.titles.insert(id.clone(), t);
        self.save()?;
        Ok(id)
    }

    /// Add one file, streamed: read once to fingerprint it, then, unless the
    /// library already holds the same bytes, stored behind the kept header.
    /// Its entry is written only after its bytes are.
    pub fn add_file(&mut self, b: &dyn Blobs, open: &dyn Fn() -> std::io::Result<Box<dyn Read>>, a: Adding, title: &str, now: i64) -> Result<String, String> {
        Self::writable(b)?;
        let t = self.local.lib.titles.get(title).ok_or("no such title")?.clone();
        let io = |e: std::io::Error| format!("{}: {e}", a.name);
        let (mut fp, mut hash, mut len) = (fingerprint::Hasher::new(&self.fp_key), blake3::Hasher::new(), 0u64);
        let mut r = open().map_err(io)?;
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = r.read(&mut buf).map_err(io)?;
            if n == 0 { break; }
            fp.update(&buf[..n]);
            hash.update(&buf[..n]);
            len += n as u64;
        }
        let fp = fingerprint::text(&fp.finish());
        let head = kept::stored_head(len, hash.finalize().as_bytes());
        // the same bytes are kept once: only when the stored copy's own
        // header (its length and hash, read back) says they are the same
        let same = self.local.prints.get(&fp).filter(|c| self.local.lib.refers(c))
            .filter(|c| b.get_range(&original(c), 0, kept::HEAD as u64).is_ok_and(|h| h == head)).cloned();
        let id = random_id()?;
        // marked before it is written: a file whose entry is then not written
        // is freed later, as what left Trash is (`free`)
        let fresh = same.is_none();
        let content = match same {
            Some(c) => c,
            None => random_id()?,
        };
        let heard = a.subtitles.iter().enumerate().take(32).filter(|(_, (_, text))| text.len() <= commonty_movies_core::subtitles::MOST_FILE);
        let started = std::time::SystemTime::now();
        let written: Vec<String> = fresh.then(|| original(&content)).into_iter().chain(heard.map(|(n, _)| subtitle_name(&id, n))).collect();
        let written = if self.space == ME { written } else { Vec::new() };
        if !written.is_empty() {
            record::change(b, ADDING, |m: &mut BTreeMap<String, i64>| {
                for name in &written { m.entry(name.clone()).or_insert(now); }
            })?;
        }
        let content = match fresh {
            false => content,
            true => {
                let c = content;
                let mut body = std::io::Read::chain(std::io::Cursor::new(head), std::io::Read::take(open().map_err(io)?, len));
                b.put_reader(&original(&c), &mut body)?;
                c
            }
        };
        // each subtitle its own object, before the entry naming it
        let mut subtitles = Vec::new();
        for (n, (lang, text)) in a.subtitles.iter().enumerate().take(32) {
            if text.len() > commonty_movies_core::subtitles::MOST_FILE { continue; }
            b.put(&subtitle_name(&id, n), text.as_bytes())?;
            subtitles.push((lang.clone(), subtitle_name(&id, n)));
        }
        let (season, episode) = if t.kind == Kind::Show { (Some(a.parsed.season.unwrap_or(1)), a.parsed.episode) } else { (None, None) };
        let v = Video { id: id.clone(), content: content.clone(), name: a.name, size: len, duration_ms: a.duration_ms, container: a.container,
            tracks: a.tracks, parsed: a.parsed, title: title.to_string(), season, episode, added: now, copy: None, subtitles, trashed: None };
        // the entry only over a file that is there: this add may have been
        // paused for longer than GRACE, and another device have freed it. Its
        // notes are renewed first, so that none does from here on
        if !written.is_empty() {
            let at = now.saturating_add(started.elapsed().map_or(0, |d| d.as_secs() as i64));
            record::change(b, ADDING, |m: &mut BTreeMap<String, i64>| {
                for name in &written { m.insert(name.clone(), at); }
            })?;
        }
        let kept = original(&v.content);
        if !b.list(&kept)?.iter().any(|(n, _)| *n == kept) { return Err(format!("{}: its file was removed before it was added; add it again", v.name)); }
        Self::put_json(b, &video_name(&id), &v)?;
        self.local.lib.videos.insert(id.clone(), v);
        self.local.prints.insert(fp, content);
        self.save()?;
        Ok(id)
    }

    /// A title changed (renamed, matched, unmatched, a still, the file that
    /// plays): written alone.
    pub fn change_title(&mut self, b: &dyn Blobs, id: &str, f: impl FnOnce(&mut Title)) -> Result<(), String> {
        Self::writable(b)?;
        if !self.local.lib.titles.contains_key(id) { return Err("no such title".into()); }
        let mut f = Some(f);
        let t: Title = record::change(b, &title_name(id), |t: &mut Title| {
            if let Some(f) = f.take() { f(t); }
            t.id = id.to_string();
        })?;
        self.local.lib.titles.insert(id.to_string(), t);
        self.save()
    }

    /// Videos added before their tracks were read at import, read now from
    /// the stored original's index (by range, never the whole film), at
    /// most `most`; nothing changed here (`set_probed` keeps them).
    pub fn probe_unread(&self, b: &dyn Blobs, most: usize) -> Vec<(String, commonty_movies_core::probe::Probe)> {
        self.local.lib.videos.values()
            .filter(|v| v.tracks.is_empty() && v.duration_ms == 0 && v.trashed.is_none())
            .take(most)
            .filter_map(|v| {
                let f = StoredFile { b, name: original(&v.content), size: v.size };
                Some((v.id.clone(), commonty_movies_core::probe::probe(&v.container, &f)?))
            })
            .collect()
    }

    /// What `probe_unread` read, each video written alone.
    pub fn set_probed(&mut self, b: &dyn Blobs, found: Vec<(String, commonty_movies_core::probe::Probe)>) -> Result<(), String> {
        Self::writable(b)?;
        if found.is_empty() { return Ok(()); }
        for (id, p) in found {
            if !self.local.lib.videos.contains_key(&id) { continue; }
            let v: Video = record::change(b, &video_name(&id), |v: &mut Video| {
                (v.tracks, v.duration_ms) = (p.tracks.clone(), p.duration_ms);
            })?;
            self.local.lib.videos.insert(id, v);
        }
        self.save()
    }

    pub fn prefs(&self) -> &Prefs { &self.local.prefs }

    /// The person's subtitle choice, kept here at once and in their own storage.
    pub fn set_prefs(&mut self, mine: &Mine, p: Prefs) -> Result<(), String> {
        self.prefs_here(p.clone())?;
        Self::store_prefs(mine, &p)
    }

    /// The person's choices, checked and kept on this device.
    pub fn prefs_here(&mut self, p: Prefs) -> Result<(), String> {
        let ok = |s: &str| s.len() <= 16 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
        if !ok(&p.language) || !matches!(p.size.as_str(), "" | "small" | "medium" | "large") { return Err("not a subtitle choice".into()); }
        if p.volume > 100 { return Err("not a volume".into()); }
        self.local.prefs = p;
        self.save()
    }

    /// The person's choices into their own storage, with nothing held.
    pub fn store_prefs(mine: &Mine, p: &Prefs) -> Result<(), String> { Self::put_json(mine.0, PREFS, p) }

    /// A video's subtitle `n` as WebVTT, and its language.
    pub fn subtitle(&self, b: &dyn Blobs, video: &str, n: usize) -> Result<(String, String), String> {
        let v = self.local.lib.videos.get(video).ok_or("no such video")?;
        let (lang, name) = v.subtitles.get(n).ok_or("no such subtitle")?;
        let text = b.get(name)?;
        if text.len() > commonty_movies_core::subtitles::MOST_FILE { return Err("a subtitle too large".into()); }
        Ok((lang.clone(), String::from_utf8_lossy(&text).into_owned()))
    }

    /// What TMDB said of a title, kept in the library (by whoever looked it
    /// up with Write).
    pub fn set_details(&mut self, b: &dyn Blobs, title: &str, d: Details) -> Result<(), String> {
        Self::writable(b)?;
        if !self.local.lib.titles.contains_key(title) { return Err("no such title".into()); }
        Self::put_json(b, &details_name(title), &d)?;
        self.local.details.insert(title.to_string(), d);
        self.save()
    }

    /// A picture into the library, named for what it shows (never a name a
    /// box could read anything from: a keyed hash of it).
    pub fn put_art(&self, b: &dyn Blobs, what: &str, jpeg: &[u8]) -> Result<String, String> {
        let name = hex_of(&blake3::keyed_hash(&self.fp_key, format!("movies art {what}").as_bytes()).as_bytes()[..12]);
        b.put(&art_name(&name), jpeg)?;
        self.recent.put(&art_name(&name), jpeg);
        let _ = self.disk.put(&art_name(&name), jpeg);
        self.art.put(&art_name(&name), Arc::new(jpeg.to_vec()));
        Ok(name)
    }

    /// A picture: from this device, else storage (and kept here after).
    pub fn art(&self, b: &dyn Blobs, name: &str) -> Result<Arc<Vec<u8>>, String> {
        if let Some(hit) = self.art_local(name) { return Ok(hit); }
        let got = b.get(&Self::art_object(name)?)?;
        Ok(self.keep_art(name, got))
    }

    /// The stored object of a picture, to read it with nothing held.
    pub fn art_object(name: &str) -> Result<String, String> {
        if !ok_name(name) { return Err("no such picture".into()); }
        Ok(art_name(name))
    }

    /// A picture read from storage, kept on this device: every poster,
    /// backdrop and still is (movies.md, Instant), outside the recent
    /// cache's cap, so a title reopened never waits on the network.
    pub fn keep_art(&self, name: &str, bytes: Vec<u8>) -> Arc<Vec<u8>> {
        let n = art_name(name);
        let _ = self.disk.put(&n, &bytes);
        let a = Arc::new(bytes);
        self.art.put(&n, a.clone());
        a
    }

    /// Only what this device holds already (the first paint never waits):
    /// memory, its kept pictures, then the recent cache of before.
    pub fn art_local(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        if !ok_name(name) { return None; }
        let n = art_name(name);
        if let Some(a) = self.art.get(&n) { return Some(a); }
        if let Some(b) = self.disk.get(&n) {
            let a = Arc::new(b);
            self.art.put(&n, a.clone());
            return Some(a);
        }
        let b = self.recent.get(&n)?;
        let _ = self.disk.put(&n, &b);
        let a = Arc::new(b);
        self.art.put(&n, a.clone());
        Some(a)
    }

    /// Every picture the screens draw that this device does not hold yet:
    /// posters, backdrops, stills of titles and of episodes.
    pub fn art_missing(&self) -> Vec<String> {
        let mut want: Vec<String> = Vec::new();
        for d in self.local.details.values() {
            let Some(f) = &d.found else { continue };
            want.extend(f.poster.iter().chain(f.backdrop.iter()).cloned());
            for eps in f.seasons.values() { want.extend(eps.values().filter_map(|e| e.still.clone())); }
        }
        want.extend(self.local.lib.titles.values().filter_map(|t| t.still.clone()));
        want.sort();
        want.dedup();
        want.retain(|n| ok_name(n) && !self.art.has(&art_name(n)) && !self.disk.has(&art_name(n)));
        want
    }

    /// The pictures this device does not hold, fetched now (after an
    /// import or a sync).
    pub fn fetch_art(&self, b: &dyn Blobs) {
        for a in self.art_missing() { let _ = self.art(b, &a); }
    }

    /// Opening bytes of a video from `from` (its start, or where the person
    /// stopped, rounded down to a MiB), kept on this device.
    pub fn warm(&self, b: &dyn Blobs, video: &str, from: u64) -> Result<Arc<Vec<u8>>, String> {
        match self.warm_plan(video, from)? {
            Ok(h) => Ok(h),
            Err(r) => { let bytes = b.get_range(&r.object, r.at, r.len)?; Ok(self.keep_head(&r, bytes)) }
        }
    }

    /// A video's opening bytes from `from` held here, else what to read for them.
    pub fn warm_plan(&self, video: &str, from: u64) -> Result<Result<Arc<Vec<u8>>, Opening>, String> {
        let v = self.local.lib.videos.get(video).ok_or("no such video")?;
        let from = from - from % (1 << 20);
        let name = head_name(video, from);
        if let Some(h) = self.heads.get(&name) { return Ok(Ok(h)); }
        if let Some(h) = self.recent.get(&name) {
            let h = Arc::new(h);
            self.heads.put(&name, h.clone());
            return Ok(Ok(h));
        }
        Ok(Err(Opening { head: name, object: original(&v.content), at: kept::HEAD as u64 + from, len: OPENING.min(v.size.saturating_sub(from)) }))
    }

    /// Opening bytes read as `warm_plan` said, kept here.
    pub fn keep_head(&self, r: &Opening, bytes: Vec<u8>) -> Arc<Vec<u8>> {
        self.recent.keep(&r.head, bytes.clone());
        let h = Arc::new(bytes);
        self.heads.put(&r.head, h.clone());
        h
    }

    /// Part of a video's file, at most MOST_READ from `start`, and its whole
    /// length: from opening bytes this device holds when they cover it, else
    /// read from storage.
    /// A video's stored object: its name, the bytes before the video in it
    /// (the kept header), the video's length and its container.
    pub fn stored(&self, video: &str) -> Result<(String, u64, u64, String), String> {
        let v = self.local.lib.videos.get(video).ok_or("no such video")?;
        Ok((original(&v.content), kept::HEAD as u64, v.size, v.container.clone()))
    }

    pub fn video_range(&self, b: &dyn Blobs, video: &str, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
        match self.video_plan(video, start, len)? {
            Range::Here(bytes, total) => Ok((bytes, total)),
            Range::Stored { name, at, len, total } => Ok((b.get_range(&name, at, len)?, total)),
        }
    }

    /// Where part of a video comes from: this device (its opening bytes or
    /// a download), or a range of storage to read with nothing held.
    pub fn video_plan(&self, video: &str, start: u64, len: u64) -> Result<Range, String> {
        let v = self.local.lib.videos.get(video).ok_or("no such video")?;
        let total = v.size;
        if start >= total { return Err("past the video's end".into()); }
        let len = len.min(MOST_READ).min(total - start);
        let base = start - start % (1 << 20);
        for from in [base, 0] {
            let name = head_name(video, from);
            let held = self.heads.get(&name).or_else(|| { let h = Arc::new(self.recent.get(&name)?); self.heads.put(&name, h.clone()); Some(h) });
            if let Some(h) = held {
                let (s, e) = (start - from, start - from + len);
                if e <= h.len() as u64 { return Ok(Range::Here(h[s as usize..e as usize].to_vec(), total)); }
            }
        }
        // a download's part, when this device holds it
        if let Some(d) = self.local.downloads.get(video).filter(|d| d.content == v.content) {
            let i = start / PART;
            if start + len <= (i + 1) * PART {
                if let Some(p) = self.disk.get(&part_name(video, i)) {
                    let s = (start - i * PART) as usize;
                    if s + len as usize <= p.len() { return Ok(Range::Here(p[s..s + len as usize].to_vec(), total)); }
                }
            } else if d.done {
                let mut out = Vec::with_capacity(len as usize);
                let mut at = start;
                while at < start + len {
                    let i = at / PART;
                    let Some(p) = self.disk.get(&part_name(video, i)) else { break };
                    let s = (at - i * PART) as usize;
                    let e = (start + len - i * PART).min(p.len() as u64) as usize;
                    if s >= e { break; }
                    out.extend_from_slice(&p[s..e]);
                    at += (e - s) as u64;
                }
                if out.len() as u64 == len { return Ok(Range::Here(out, total)); }
            }
        }
        Ok(Range::Stored { name: original(&v.content), at: kept::HEAD as u64 + start, len, total })
    }

    /// The downloads on this device.
    pub fn downloads(&self) -> &BTreeMap<String, Download> { &self.local.downloads }

    /// Begin keeping a video here (its parts come with `download_part`).
    /// `copy`: the phone-friendly copy, when there is one, rather than the
    /// original.
    pub fn download_start(&mut self, video: &str, copy: bool, now: i64) -> Result<Download, String> {
        let v = self.local.lib.videos.get(video).ok_or("no such video")?;
        let content = match (&v.copy, copy) { (Some(c), true) => c.clone(), _ => v.content.clone() };
        let d = self.local.downloads.entry(video.to_string()).or_insert(Download { at: now, content: content.clone(), size: v.size, done: false });
        if d.content != content { *d = Download { at: now, content, size: v.size, done: false }; }
        let d = d.clone();
        self.save()?;
        Ok(d)
    }

    /// Part `i` of a download, from storage into this device's cache (a
    /// part already here is not read again). Whether it was the last.
    pub fn download_part(&self, b: &dyn Blobs, video: &str, i: u64) -> Result<bool, String> {
        let d = self.local.downloads.get(video).ok_or("not downloading")?;
        let parts = d.size.div_ceil(PART);
        if i >= parts { return Ok(true); }
        let name = part_name(video, i);
        if !self.disk.has(&name) {
            let len = PART.min(d.size - i * PART);
            let bytes = b.get_range(&original(&d.content), kept::HEAD as u64 + i * PART, len)?;
            if bytes.len() as u64 != len { return Err("a part cut short".into()); }
            self.disk.put(&name, &bytes)?;
        }
        Ok(i + 1 == parts)
    }

    pub fn download_done(&mut self, video: &str) -> Result<(), String> {
        if let Some(d) = self.local.downloads.get_mut(video) { d.done = true; }
        self.save()
    }

    /// A download gone from this device, every part.
    pub fn download_remove(&mut self, video: &str) -> Result<(), String> {
        if let Some(d) = self.local.downloads.remove(video) {
            for i in 0..d.size.div_ceil(PART) { self.disk.remove(&part_name(video, i)); }
        }
        self.save()
    }

    /// Bytes the downloads take.
    pub fn downloaded_bytes(&self) -> u64 { self.local.downloads.values().map(|d| d.size).sum() }

    /// Room for `more` bytes within `limit`: the oldest downloads already
    /// watched go first, never one not watched. Whether there is room now.
    pub fn download_room(&mut self, more: u64, limit: u64) -> Result<bool, String> {
        let watched: std::collections::BTreeSet<String> = progress::watched(&self.local.records).into_iter().map(str::to_string).collect();
        let mut old: Vec<(i64, String)> = self.local.downloads.iter().filter(|(v, _)| watched.contains(*v)).map(|(v, d)| (d.at, v.clone())).collect();
        old.sort();
        for (_, v) in old {
            if self.downloaded_bytes() + more <= limit { break; }
            self.download_remove(&v)?;
        }
        Ok(self.downloaded_bytes() + more <= limit)
    }

    /// With auto-remove: the downloads watched to the end go, and for each
    /// show downloaded, its next episodes up to `ahead` are what should be
    /// here. The videos to download now.
    pub fn download_rounds(&mut self) -> Result<Vec<String>, String> {
        if !self.local.prefs.auto_remove { return Ok(Vec::new()); }
        let watched: std::collections::BTreeSet<String> = progress::watched(&self.local.records).into_iter().map(str::to_string).collect();
        let shows: std::collections::BTreeSet<String> = self.local.downloads.keys()
            .filter_map(|v| self.local.lib.videos.get(v)).filter(|v| v.season.is_some()).map(|v| v.title.clone()).collect();
        let gone: Vec<String> = self.local.downloads.keys().filter(|v| watched.contains(*v)).cloned().collect();
        for v in gone { self.download_remove(&v)?; }
        let mut want = Vec::new();
        for show in shows {
            let eps = self.local.lib.episodes(&show);
            let ahead = usize::from(self.local.prefs.ahead.clamp(1, 20));
            want.extend(eps.iter().filter(|e| !watched.contains(&e.id)).take(ahead).filter(|e| !self.local.downloads.contains_key(&e.id)).map(|e| e.id.clone()));
        }
        Ok(want)
    }

    /// Where the person stopped, kept here at once and in their own storage
    /// when `store` (pause, close, every two minutes).
    pub fn set_place(&mut self, mine: &Mine, video: &str, p: Place, store: bool) -> Result<(), String> {
        let title = self.place_here(video, p, store)?;
        if store {
            self.store_record(mine, &title)?;
            self.sent(&title)?;
        }
        Ok(())
    }

    /// Titles whose place was kept here and not yet sent to the person's own storage.
    pub fn unsent(&self) -> Vec<String> { self.local.unsent.iter().cloned().collect() }

    /// Where the person stopped, kept on this device; the title it is of.
    /// With `store`, the title is marked not sent until `sent` says it was:
    /// the mark is kept with the library, so a save that fails is sent at
    /// the next sync (`send_unsent`) and not only when the title is played again.
    pub fn place_here(&mut self, video: &str, p: Place, store: bool) -> Result<String, String> {
        let title = self.local.lib.videos.get(video).ok_or("no such video")?.title.clone();
        self.local.records.entry(title.clone()).or_default().set_place(video, p);
        if store { self.local.unsent.insert(title.clone()); }
        self.save()?;
        Ok(title)
    }

    /// The title's record reached the person's own storage.
    pub fn sent(&mut self, title: &str) -> Result<(), String> {
        if self.local.unsent.remove(title) { self.save()?; }
        Ok(())
    }

    /// Send every title marked not sent; how many were sent. One that fails
    /// stays marked, and the others are still tried.
    pub fn send_unsent(&mut self, mine: &Mine) -> Result<usize, String> {
        let mut sent = 0;
        for title in self.unsent() {
            match self.store_record(mine, &title) {
                Ok(()) => { self.sent(&title)?; sent += 1; }
                Err(e) => eprintln!("movies: the place in {title} not sent yet: {e}"),
            }
        }
        Ok(sent)
    }

    /// A title's record as it goes to the person's own storage, to store
    /// with nothing held (`store_record_as`).
    pub fn record_of(&self, title: &str) -> Result<(progress::Personal, Record), String> {
        let name = progress::personal(&self.space, title).ok_or("not a title")?;
        Ok((name, self.local.records.get(title).cloned().unwrap_or_default()))
    }

    /// A record into the person's own storage, another device's newer
    /// places kept, not overwritten.
    pub fn store_record_as(mine: &Mine, name: &progress::Personal, r: Record) -> Result<(), String> {
        mine.0.update(name.as_str(), record::join_progress, &mut |there| {
            let merged = match there {
                Some(b) => r.merge(&serde_json::from_slice::<Record>(b).map_err(|e| format!("this title's record cannot be read, so it is kept: {e}"))?),
                None => r.clone(),
            };
            serde_json::to_vec(&merged).map(Some).map_err(|e| e.to_string())
        }).map(drop)
    }

    pub fn rate(&mut self, mine: &Mine, title: &str, stars: Option<u8>, now: i64) -> Result<(), String> {
        if !self.local.lib.titles.contains_key(title) { return Err("no such title".into()); }
        self.local.records.entry(title.to_string()).or_default().rate(stars, now)?;
        self.save()?;
        self.store_record(mine, title)
    }

    pub fn list(&mut self, mine: &Mine, title: &str, on: bool, now: i64) -> Result<(), String> {
        if !self.local.lib.titles.contains_key(title) { return Err("no such title".into()); }
        let r = self.local.records.entry(title.to_string()).or_default();
        r.listed = on;
        r.marked = r.marked.max(now);
        self.save()?;
        self.store_record(mine, title)
    }

    // A record goes only to the person's own storage, under the one name
    // `progress::personal` makes (proofs/model/Movies/Progress.lean).
    fn store_record(&self, mine: &Mine, title: &str) -> Result<(), String> {
        let (name, r) = self.record_of(title)?;
        Self::store_record_as(mine, &name, r)
    }

    pub fn trash(&mut self, b: &dyn Blobs, title: &str, now: i64) -> Result<(), String> {
        Self::writable(b)?;
        self.catch_up(b)?;
        if !self.local.lib.titles.contains_key(title) { return Err("no such title".into()); }
        let t: Title = record::change(b, &title_name(title), |t: &mut Title| t.trashed = Some(now))?;
        self.local.lib.titles.insert(title.to_string(), t);
        for id in self.videos_of(title) {
            let v: Video = record::change(b, &video_name(&id), |v: &mut Video| {
                v.trashed.get_or_insert(now);
            })?;
            self.local.lib.videos.insert(id, v);
        }
        self.save()
    }
    pub fn restore(&mut self, b: &dyn Blobs, title: &str) -> Result<(), String> {
        Self::writable(b)?;
        self.catch_up(b)?;
        if !self.local.lib.titles.contains_key(title) { return Err("no such title".into()); }
        // the videos that went with the title, and not one trashed alone
        let mut when = None;
        let t: Title = record::change(b, &title_name(title), |t: &mut Title| when = t.trashed.take())?;
        self.local.lib.titles.insert(title.to_string(), t);
        for id in self.videos_of(title) {
            let v: Video = record::change(b, &video_name(&id), |v: &mut Video| {
                if v.trashed == when { v.trashed = None; }
            })?;
            self.local.lib.videos.insert(id, v);
        }
        self.save()
    }
    fn videos_of(&self, title: &str) -> Vec<String> {
        self.local.lib.videos.values().filter(|v| v.title == title).map(|v| v.id.clone()).collect()
    }

    /// The titles, videos and Trash's days as storage has them now. True only
    /// if every record was read: else something may refer to a file unseen
    fn catch_up(&mut self, b: &dyn Blobs) -> Result<bool, String> {
        let mut whole = true;
        for prefix in ["movies/t/", "movies/v/"] {
            let (listed, folded_all) = folded(b, prefix, record::join);
            whole &= folded_all;
            let mut seen = std::collections::BTreeSet::new();
            for (name, stamp) in listed? {
                let id = name[prefix.len()..].to_string();
                if !ok_name(&id) {
                    // a copy not folded in: what it refers to is not known
                    whole = false;
                    continue;
                }
                seen.insert(id.clone());
                let held = if prefix == "movies/t/" { self.local.lib.titles.contains_key(&id) } else { self.local.lib.videos.contains_key(&id) };
                if held && self.local.stamps.get(&name) == Some(&stamp) { continue; }
                let bytes = match b.get(&name) {
                    Ok(bytes) => bytes,
                    Err(e) => { eprintln!("movies: {name} not read: {e}"); whole = false; continue; }
                };
                let read = if prefix == "movies/t/" {
                    serde_json::from_slice::<Title>(&bytes).ok().filter(|t| t.id == id).map(|t| self.local.lib.titles.insert(id, t)).is_some()
                } else {
                    serde_json::from_slice::<Video>(&bytes).ok().filter(|v| v.id == id).map(|v| self.local.lib.videos.insert(id, v)).is_some()
                };
                if read { self.local.stamps.insert(name, stamp); } else { whole = false; }
            }
            if prefix == "movies/t/" { self.local.lib.titles.retain(|k, _| seen.contains(k)); }
            else { self.local.lib.videos.retain(|k, _| seen.contains(k)); }
        }
        if b.list(TRASH)?.iter().any(|(n, _)| n == TRASH) {
            self.local.trash_days = Some(serde_json::from_slice(&b.get(TRASH)?).map_err(|e| format!("Trash's days cannot be read: {e}"))?);
        }
        Ok(whole)
    }

    /// Files whose time in Trash is up leave the library, read again from
    /// storage first. Their originals and subtitles are only marked then, and
    /// freed at a later call, at least GRACE (7 days) on, if storage read
    /// again still has nothing referring to them: a restore made meanwhile on
    /// another device keeps its film (photos' freeing rules). How many left
    pub fn purge(&mut self, b: &dyn Blobs, now: i64) -> Result<usize, String> {
        Self::writable(b)?;
        self.catch_up(b)?;
        let days = self.trash_days();
        let gone: Vec<Video> = self.local.lib.expired(now, days).into_iter().cloned().collect();
        let mut marks = BTreeMap::new();
        for v in &gone {
            for name in std::iter::once(&v.content).chain(&v.copy).map(|c| original(c)).chain(v.subtitles.iter().map(|s| s.1.clone())) {
                marks.insert(name, now);
            }
        }
        // marked before any entry goes: a crash leaves no file nobody frees
        if !marks.is_empty() {
            record::change(b, MARKS, |m: &mut BTreeMap<String, i64>| {
                for (name, at) in &marks { m.entry(name.clone()).or_insert(*at); }
            })?;
        }
        for v in &gone {
            b.delete(&video_name(&v.id))?;
            self.freed.insert(video_name(&v.id));
            self.local.lib.videos.remove(&v.id);
        }
        let empty: Vec<String> = self.local.lib.titles.values().filter(|t| t.trashed.is_some() && self.local.lib.videos.values().all(|v| v.title != t.id)).map(|t| t.id.clone()).collect();
        for t in &empty { b.delete(&title_name(t))?; self.freed.insert(title_name(t)); self.local.lib.titles.remove(t); }
        self.free(b, now)?;
        self.save()?;
        Ok(gone.len())
    }

    // marked files nothing has referred to for GRACE, by the mark's clock and
    // by this device's own since it first saw the mark
    fn free(&mut self, b: &dyn Blobs, now: i64) -> Result<(), String> {
        if !b.list(MARKS)?.iter().any(|(n, _)| n == MARKS) { return Ok(()); }
        let marks: BTreeMap<String, i64> = serde_json::from_slice(&b.get(MARKS)?).map_err(|e| format!("Trash's marks cannot be read: {e}"))?;
        self.local.marked.retain(|n, _| marks.contains_key(n));
        for name in marks.keys() { self.local.marked.entry(name.clone()).or_insert(now); }
        // clocks that disagree, or a record not read: nothing is freed
        if marks.values().any(|at| *at > now + CLOCK_DOUBT) || !self.catch_up(b)? { return Ok(()); }
        let mut done = Vec::new();
        for (name, at) in &marks {
            let used = match (name.strip_prefix("movies/o/"), name.strip_prefix("movies/s/").and_then(|n| n.split_once('/'))) {
                (Some(content), _) => self.local.lib.refers(content),
                (None, Some((video, _))) => self.local.lib.videos.contains_key(video),
                // not a name this frees
                _ => true,
            };
            if !used {
                let first = self.local.marked.get(name).copied().unwrap_or(now);
                if now.saturating_sub(*at) < GRACE || now.saturating_sub(first) < GRACE { continue; }
                b.delete(name)?;
            }
            done.push(name.clone());
        }
        if !done.is_empty() {
            record::change(b, MARKS, |m: &mut BTreeMap<String, i64>| m.retain(|n, _| !done.contains(n)))?;
        }
        Ok(())
    }

    // What an add noted and no entry names (ADDING), freed in the person's own
    // library only: a shared one does not say how old its view is, and a
    // refresh only reads it. In three steps, so that storage is never asked
    // with the library held: `read_unadded`, `due_unadded`, `free_unadded`.

    /// The notes of adds and the entries storage lists now. None: no notes.
    pub fn read_unadded(b: &dyn Blobs) -> Result<Option<Unadded>, String> {
        Self::writable(b)?;
        let notes = Self::notes(b)?;
        if notes.is_empty() { return Ok(None); }
        let mut entries = Vec::new();
        for prefix in ["movies/t/", "movies/v/"] { entries.extend(b.list(prefix)?); }
        Ok(Some(Unadded { notes, entries }))
    }

    fn notes(b: &dyn Blobs) -> Result<BTreeMap<String, i64>, String> {
        if !b.list(ADDING)?.iter().any(|(n, _)| n == ADDING) { return Ok(BTreeMap::new()); }
        serde_json::from_slice(&b.get(ADDING)?).map_err(|e| format!("the notes of adds cannot be read: {e}"))
    }

    /// Which of them may go now, each with its note's time: those no entry
    /// names, noted GRACE ago by the note's clock and first seen GRACE ago by
    /// this device's. Nothing unless this library holds exactly the entries
    /// storage lists. Also the notes whose entry is there.
    pub fn due_unadded(&mut self, read: &Unadded, now: i64) -> Result<Due, String> {
        let mut due = Due::default();
        if self.space != ME || !self.unread.is_empty() || read.entries.iter().any(|(n, stamp)| self.local.stamps.get(n) != Some(stamp)) { return Ok(due); }
        // clocks that disagree: nothing is freed
        if read.notes.values().any(|at| *at > now + CLOCK_DOUBT) { return Ok(due); }
        self.local.noted.retain(|n, _| read.notes.contains_key(n));
        for (name, at) in &read.notes {
            let used = match (name.strip_prefix("movies/o/"), name.strip_prefix("movies/s/").and_then(|n| n.split_once('/'))) {
                (Some(content), _) => self.local.lib.refers(content),
                (None, Some((video, _))) => self.local.lib.videos.contains_key(video),
                // not a name this frees
                _ => true,
            };
            if used { due.used.insert(name.clone(), *at); continue; }
            let first = *self.local.noted.entry(name.clone()).or_insert(now);
            if now.saturating_sub(*at) >= GRACE && now.saturating_sub(first) >= GRACE { due.gone.insert(name.clone(), *at); }
        }
        self.save()?;
        Ok(due)
    }

    /// Delete them, each only while its note is as it was read: an add that
    /// goes on renews its note first. The notes done with are dropped.
    pub fn free_unadded(b: &dyn Blobs, due: Due) -> Result<(), String> {
        let mut done = due.used;
        for (name, at) in due.gone {
            if Self::notes(b)?.get(&name) != Some(&at) { continue; }
            // one noted and never written is as good as gone
            if let Err(e) = b.delete(&name) {
                if b.list(&name)?.iter().any(|(n, _)| *n == name) { return Err(e); }
            }
            done.insert(name, at);
        }
        if !done.is_empty() {
            record::change(b, ADDING, |m: &mut BTreeMap<String, i64>| m.retain(|n, at| done.get(n) != Some(at)))?;
        }
        Ok(())
    }

    /// The titles TMDB should be asked about now (movies.md, Metadata).
    pub fn due(&self, now: i64) -> Vec<&Title> {
        self.local.lib.titles().filter(|t| !t.unmatched && meta::due(self.local.details.get(&t.id), now)).collect()
    }
}
