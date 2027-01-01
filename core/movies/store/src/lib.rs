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
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

mod bar;
mod here;
pub mod outlived;
mod record;
pub mod tv;
pub use bar::Bar;
pub use here::Kept;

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

/// A video whose own subtitles were not all read, nor said, when it was added.
pub struct Wordless { pub id: String, content: String, container: String, size: u64 }

impl Wordless {
    fn of(v: &Video) -> Wordless { Wordless { id: v.id.clone(), content: v.content.clone(), container: v.container.clone(), size: v.size } }
}

/// A video's subtitles as WebVTT, and those that cannot be read: each one's
/// language, then its text or why.
#[derive(Clone)]
pub struct Words { pub read: Vec<(String, String)>, pub unread: Vec<(String, String)> }

// what an import before MP4's timed text, or a zlib track, was read said of it
fn old_reason(why: &str) -> bool { why.starts_with("tx3g subtitles in a .") || why == "zlib compression" }

/// Whether a video's file holds more text tracks than were kept or said of it:
/// an import before they were read says nothing of them.
pub fn is_wordless(v: &Video) -> bool {
    use commonty_movies_core::subtitles::is_text;
    let holds = v.tracks.iter().filter(|t| t.kind == "text" && (is_text(&t.codec) || t.codec == "tx3g")).count();
    v.trashed.is_none() && (v.unread.iter().any(|u| old_reason(&u.1)) || v.subtitles.len() + v.unread.len() < holds)
}

/// The subtitles of a stored original, read from its index and its text's
/// own places, never the whole film; None when storage does not answer.
pub fn read_words(b: &dyn Blobs, v: &Wordless) -> Option<Words> {
    use commonty_movies_core::subtitles::{mkv_text_by_index, mp4_text, vtt, UNREACHED};
    let f = StoredFile { b, name: original(&v.content), size: v.size };
    let tracks = if matches!(v.container.as_str(), "mkv" | "webm") { mkv_text_by_index(&f) } else { mp4_text(&f) };
    if tracks.is_empty() || tracks.iter().any(|t| t.unread.as_deref() == Some(UNREACHED)) { return None; }
    let mut w = Words { read: Vec::new(), unread: Vec::new() };
    for t in tracks {
        if let Some(why) = t.unread { w.unread.push((t.language, why)); }
        else if t.cues.is_empty() { w.unread.push((t.language, "no lines in it".into())); }
        else { w.read.push((t.language, vtt(&t.cues))); }
    }
    Some(w)
}

fn details_name(id: &str) -> String { format!("movies/m/{id}") }
pub fn art_name(name: &str) -> String { format!("movies/art/{name}") }
fn original(content: &str) -> String { format!("movies/o/{content}") }
fn head_name(id: &str, from: u64) -> String { format!("movies/h/{id}-{from}") }
const STATE: &str = "movies/state";
const TRASH: &str = "movies/trash";
// originals and subtitles waiting to be freed, and since when
const MARKS: &str = "movies/marks";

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
    // records an older version kept, without what it did not know of them: each
    // is read once more, and until then stands as it is, its stamp the version
    // a change is made on. None: an older version wrote this
    #[serde(default)]
    again: Option<std::collections::BTreeSet<String>>,
    // films a person here changed that were deleted elsewhere, to be said once
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gone: Vec<String>,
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
    /// kept as every app's things are now, under this id (`here.rs`): these
    /// parts go once all of it is there
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kept_as: String,
}

/// Sends files to the library's storage with the library not held.
pub struct Adder {
    fp_key: [u8; 32],
    // the originals the library holds, by fingerprint where this device added them
    prints: BTreeMap<String, String>,
    // and all of them by length: each original, and the video it is unless that is in Trash
    sizes: BTreeMap<u64, Vec<(String, Option<Added>)>>,
}

/// A video and its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    pub video: String,
    pub title: String,
    /// it was in the library already, byte for byte: nothing was added
    pub already: bool,
}

/// A file sent: in storage, with no entry yet.
pub struct Sent {
    id: String,
    content: String,
    // its bytes are a copy that was in the library already
    shares: bool,
    already: Option<Added>,
    print: String,
    len: u64,
    subtitles: Vec<(String, String)>,
    texts: Vec<String>,
}

impl Adder {
    /// The file's original (the same bytes are kept once) and its subtitles.
    /// One that is in the library, not in Trash, is not sent.
    pub fn send(&self, b: &dyn Blobs, open: &dyn Fn() -> std::io::Result<Box<dyn Read>>, a: &Adding) -> Result<Sent, String> { self.send_as(b, open, a, false) }

    // `again`: a second entry of the same bytes is wanted
    fn send_as(&self, b: &dyn Blobs, open: &dyn Fn() -> std::io::Result<Box<dyn Read>>, a: &Adding, again: bool) -> Result<Sent, String> {
        Movies::writable(b)?;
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
        let print = fingerprint::text(&fp.finish());
        let head = kept::stored_head(len, hash.finalize().as_bytes());
        // the same bytes are kept once: only when the stored copy's own
        // header (its length and hash, read back) says they are the same
        let sized = self.sizes.get(&len).map(Vec::as_slice).unwrap_or_default();
        let mut may: Vec<&String> = self.prints.get(&print).into_iter().collect();
        for (c, _) in sized { if !may.contains(&c) { may.push(c); } }
        let same = may.into_iter().find(|c| b.get_range(&original(c), 0, kept::HEAD as u64).is_ok_and(|h| h == head)).cloned();
        let shares = same.is_some();
        let already = if again { None } else { same.as_ref().and_then(|s| sized.iter().find_map(|(c, v)| if c == s { v.clone() } else { None })) };
        let content = match same {
            Some(c) => c,
            None => {
                let c = random_id()?;
                let mut body = std::io::Read::chain(std::io::Cursor::new(head), std::io::Read::take(open().map_err(io)?, len));
                b.put_reader(&original(&c), &mut body)?;
                c
            }
        };
        let id = random_id()?;
        // each subtitle its own object, before the entry naming it
        let (mut subtitles, mut texts) = (Vec::new(), Vec::new());
        for (n, (lang, text)) in a.subtitles.iter().enumerate().take(if already.is_some() { 0 } else { 32 }) {
            if text.len() > commonty_movies_core::subtitles::MOST_FILE { continue; }
            b.put(&subtitle_name(&id, n), text.as_bytes())?;
            subtitles.push((lang.clone(), subtitle_name(&id, n)));
            texts.push(text.clone());
        }
        Ok(Sent { id, content, shares, already, print, len, subtitles, texts })
    }
}

/// Add a file, holding the library only for the moment its entry is made: it
/// is read, and films play, while the file goes up. One that is there already,
/// byte for byte, is not added again; another version of a film is.
pub fn add(lib: &std::sync::RwLock<Movies>, b: &dyn Blobs, open: &dyn Fn() -> std::io::Result<Box<dyn Read>>, a: Adding, now: i64) -> Result<Added, String> {
    loop {
        let adder = lib.read().unwrap_or_else(|e| e.into_inner()).adder();
        let sent = adder.send(b, open, &a)?;
        if let Some(done) = lib.write().unwrap_or_else(|e| e.into_inner()).enter(b, sent, a.clone(), now)? { return Ok(done); }
    }
}

/// A download's part: bytes of the video, sealed alone.
pub const PART: u64 = 4 << 20;
fn part_name(video: &str, i: u64) -> String { format!("movies/d/{video}-{i}") }

/// What a person chose for subtitles, kept in their own storage, the same
/// on every device and in every library (movies.md, Subtitles).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prefs {
    /// the language shown, "off" for none; empty while none was chosen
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
    /// the soundtrack's language, where a film has several; empty while none was chosen
    #[serde(default)]
    pub sound: String,
}

fn full() -> u8 { 100 }

fn on() -> bool { true }

impl Default for Prefs {
    fn default() -> Prefs { Prefs { language: String::new(), size: String::new(), auto_remove: false, ahead: 0, lookup: true, volume: 100, muted: false, sound: String::new() } }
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

impl Fetched {
    /// These are not there, though storage has them (`outlived::settle`).
    pub fn without(&mut self, hidden: &std::collections::BTreeSet<String>) {
        for (_, listed) in &mut self.lists { listed.retain(|(n, _)| !hidden.contains(n)); }
        self.got.retain(|n, _| !hidden.contains(n));
        self.failed.retain(|n| !hidden.contains(n));
    }
}

/// What a refresh starts from: the stamps this device has read, and how
/// many changes it had made then.
#[derive(Clone)]
pub struct Snapshot { stamps: BTreeMap<String, String>, again: std::collections::BTreeSet<String>, changes: u64, space: String }

/// Opening bytes to read from storage: the object, from where, how much.
pub struct Opening { head: String, pub object: String, pub at: u64, pub len: u64 }

/// Where a range of a video comes from: this device, or storage.
pub enum Range {
    Here(Vec<u8>, u64),
    Stored { name: String, at: u64, len: u64, total: u64 },
}

/// A file to add, as the Import screen settled it.
#[derive(Clone)]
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
    /// text tracks it holds that could not be read, each its language and why
    pub unread: Vec<(String, String)>,
}

impl Movies {
    pub fn open(dir: &Path, key: [u8; 32], fp_key: [u8; 32], space: &str) -> Result<Movies, String> { Movies::open_with(dir, key, fp_key, space, RECENT) }

    /// Opened with the recent cache's cap, in bytes (0 keeps none).
    pub fn open_with(dir: &Path, key: [u8; 32], fp_key: [u8; 32], space: &str, recent: u64) -> Result<Movies, String> {
        if !ok_name(space) { return Err("not a space".into()); }
        let disk = Disk::new(dir, key)?;
        let mut local: Local = disk.get(STATE).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if local.again.is_none() {
            local.again = Some(local.stamps.keys().filter(|n| n.starts_with("movies/t/") || n.starts_with("movies/v/")).cloned().collect());
        }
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
        let settled = outlived::settle(b, &|v| self.file_of(v))?;
        self.say_gone(settled.gone)?;
        let mut f = Self::fetch(self.snapshot(), b, mine)?;
        f.without(&settled.hidden);
        if let Some(f) = self.apply(f)? { self.apply_over(f)?; }
        self.send_unsent(mine)?;
        Ok(())
    }

    /// The title and the original of a video.
    pub fn file_of(&self, video: &str) -> Option<(String, String)> { self.local.lib.videos.get(video).map(|v| (v.title.clone(), v.content.clone())) }

    /// Films a person changed here that were deleted on another device, their
    /// files too: kept until `gone_said`.
    pub fn gone(&self) -> &[String] { &self.local.gone }
    pub fn say_gone(&mut self, names: Vec<String>) -> Result<(), String> {
        if names.is_empty() { return Ok(()); }
        self.local.gone.extend(names);
        self.save()
    }
    pub fn gone_said(&mut self) -> Result<(), String> {
        if self.local.gone.is_empty() { return Ok(()); }
        self.local.gone.clear();
        self.save()
    }

    /// Where a refresh read without the library held starts from.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot { stamps: self.local.stamps.clone(), again: self.local.again.clone().unwrap_or_default(), changes: self.changes.load(Ordering::SeqCst), space: self.space.clone() }
    }

    /// What changed in storage since `from`, read with nothing held: the
    /// pictures and the player go on reading the library meanwhile.
    pub fn fetch(from: Snapshot, b: &dyn Blobs, mine: &Mine) -> Result<Fetched, String> {
        let mut lists = Vec::new();
        let mut got = BTreeMap::new();
        // entries that did not come: the rest are read, these tried again next time
        let mut failed = Vec::new();
        // one read once more that does not come leaves the others for the next
        // time: the library has them, and a silent box is waited for once
        let mut again = true;
        for (prefix, kind) in [("movies/t/", 0u8), ("movies/v/", 1), ("movies/m/", 2)] {
            let listed = folded(b, prefix, record::join).0?;
            for (name, stamp) in &listed {
                let known = from.stamps.get(name) == Some(stamp);
                if !ok_name(&name[prefix.len()..]) || known && !(again && from.again.contains(name)) { continue; }
                match b.get(name) {
                    Ok(bytes) => { got.insert(name.clone(), bytes); }
                    Err(e) if known => { eprintln!("movies: {name} not read once more: {e}"); again = false; }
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
                if read { self.taken(name, stamp); } else { unread.insert(name); }
            }
            if let Some(again) = &mut self.local.again { again.retain(|n| n.strip_prefix(prefix).is_none_or(|id| seen.contains(id))); }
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
        self.follow();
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
        self.follow();
        self.unread = unread;
        self.save()
    }

    fn put_json<T: Serialize>(b: &dyn Blobs, name: &str, v: &T) -> Result<(), String> {
        b.put(name, &serde_json::to_vec(v).map_err(|e| e.to_string())?)
    }

    // a record of the library read whole
    fn taken(&mut self, name: String, stamp: String) {
        if let Some(again) = &mut self.local.again { again.remove(&name); }
        self.local.stamps.insert(name, stamp);
    }

    // a new record, and the version it is: what a person changes of it next is
    // made on that one, also before a refresh has listed it
    fn put_new<T: Serialize>(&mut self, b: &dyn Blobs, name: &str, v: &T) -> Result<(), String> {
        if let Some(stamp) = b.put_stamped(name, &serde_json::to_vec(v).map_err(|e| e.to_string())?)? {
            self.local.stamps.insert(name.to_string(), stamp);
        }
        Ok(())
    }

    /// A title for a file being added: the library's of the same kind and
    /// name, else a new one.
    pub fn title_for(&mut self, b: &dyn Blobs, kind: Kind, name: &str, year: Option<u32>, now: i64) -> Result<String, String> {
        Self::writable(b)?;
        let p = Parsed { title: name.to_string(), year, ..Default::default() };
        if let Some(t) = self.local.lib.find_title(kind, &p) { return Ok(t.id.clone()); }
        let id = random_id()?;
        let t = Title { id: id.clone(), kind, name: name.to_string(), year, tmdb: None, unmatched: false, added: now, main: None, still: None, trashed: None, other: Default::default() };
        self.put_new(b, &title_name(&id), &t)?;
        self.local.lib.titles.insert(id.clone(), t);
        self.save()?;
        Ok(id)
    }

    /// Something of this device's own, kept sealed beside the library (the
    /// files an import still has to add); `None` where nothing is kept.
    pub fn local(&self, name: &str) -> Result<Option<Vec<u8>>, String> { self.disk.kept(&format!("local/{name}")) }
    pub fn put_local(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.disk.keep(&format!("local/{name}"), bytes) }

    /// What sending a file needs of the library: taken from it at once, so the
    /// library is free while the file is read and goes up.
    pub fn adder(&self) -> Adder {
        let held: std::collections::BTreeSet<&str> = self.local.lib.videos.values().flat_map(|v| std::iter::once(&v.content).chain(&v.copy)).map(String::as_str).collect();
        let lib = &self.local.lib;
        let mut sizes: BTreeMap<u64, Vec<(String, Option<Added>)>> = BTreeMap::new();
        for v in lib.videos.values() {
            let shown = v.trashed.is_none() && lib.titles.get(&v.title).is_some_and(|t| t.trashed.is_none());
            sizes.entry(v.size).or_default().push((v.content.clone(), shown.then(|| Added { video: v.id.clone(), title: v.title.clone(), already: true })));
        }
        Adder { fp_key: self.fp_key, sizes, prints: self.local.prints.iter().filter(|(_, c)| held.contains(c.as_str())).map(|(p, c)| (p.clone(), c.clone())).collect() }
    }

    /// The entry of a file sent, and its title if it has none yet. `None`: the
    /// stored copy it was to share left the library meanwhile, and may be
    /// freed; it is sent again.
    pub fn enter(&mut self, b: &dyn Blobs, sent: Sent, a: Adding, now: i64) -> Result<Option<Added>, String> {
        Self::writable(b)?;
        if sent.shares && !self.local.lib.refers(&sent.content) { return Ok(None); }
        if let Some(there) = sent.already { return Ok(self.local.lib.videos.get(&there.video).is_some_and(|v| v.trashed.is_none()).then_some(there)); }
        let title = self.title_for(b, a.kind, &a.title, a.year, now)?;
        let id = self.enter_in(b, sent, a, &title, now)?;
        Ok(Some(Added { video: id, title, already: false }))
    }

    /// Add a file to a title: its original first (kept once, however often the
    /// same bytes are added), then its entry.
    pub fn add_file(&mut self, b: &dyn Blobs, open: &dyn Fn() -> std::io::Result<Box<dyn Read>>, a: Adding, title: &str, now: i64) -> Result<String, String> {
        if !self.local.lib.titles.contains_key(title) { return Err("no such title".into()); }
        let sent = self.adder().send_as(b, open, &a, true)?;
        self.enter_in(b, sent, a, title, now)
    }

    fn enter_in(&mut self, b: &dyn Blobs, sent: Sent, a: Adding, title: &str, now: i64) -> Result<String, String> {
        let t = self.local.lib.titles.get(title).ok_or("no such title")?;
        let (season, episode) = if t.kind == Kind::Show { (Some(a.parsed.season.unwrap_or(1)), a.parsed.episode) } else { (None, None) };
        // its subtitles are kept on this device too: one is read while a sync or
        // a slow box holds storage, and must not wait for it
        for ((_, name), text) in sent.subtitles.iter().zip(&sent.texts) { let _ = self.disk.put(name, text.as_bytes()); }
        let v = Video { id: sent.id.clone(), content: sent.content.clone(), name: a.name, size: sent.len, duration_ms: a.duration_ms, container: a.container,
            tracks: a.tracks, parsed: a.parsed, title: title.to_string(), from: None, season, episode, added: now, copy: None, subtitles: sent.subtitles, unread: a.unread, trashed: None, other: Default::default() };
        self.put_new(b, &video_name(&sent.id), &v)?;
        self.local.lib.videos.insert(sent.id.clone(), v);
        self.local.prints.insert(sent.print, sent.content);
        self.save()?;
        Ok(sent.id)
    }

    /// A title changed by a person (renamed, matched, unmatched, the file that
    /// plays): written alone.
    pub fn change_title(&mut self, b: &dyn Blobs, id: &str, mut f: impl FnMut(&mut Title)) -> Result<(), String> {
        Self::writable(b)?;
        let was = self.local.lib.titles.get(id).ok_or("no such title")?.clone();
        let t = self.change_here(b, &title_name(id), &was, |t: &mut Title| {
            f(t);
            t.id = id.to_string();
        })?;
        self.local.lib.titles.insert(id.to_string(), t);
        self.save()
    }

    /// A still from a film's own frames, which the app takes by itself: it
    /// waits for no box, and brings no title back that was deleted elsewhere.
    pub fn set_still(&mut self, b: &dyn Blobs, id: &str, still: &str) -> Result<(), String> {
        Self::writable(b)?;
        let (name, was) = (title_name(id), self.local.lib.titles.get(id).ok_or("no such title")?.clone());
        if !record::there(b, &name)? { return Err("it is no longer in the library".into()); }
        let t = self.change_as(b, &name, &was, |t: &mut Title| t.still = Some(still.to_string()), false)?;
        self.local.lib.titles.insert(id.to_string(), t);
        self.save()
    }

    /// Episodes that came in as a show each, put together under `name`: in the
    /// library's show of that name, else in the first of them, which takes it.
    /// Their files stay as they are. The show they are in now.
    pub fn together(&mut self, b: &dyn Blobs, videos: &[String], name: &str) -> Result<String, String> {
        Self::writable(b)?;
        let first = videos.first().and_then(|v| self.local.lib.videos.get(v)).ok_or("no such episode")?.title.clone();
        let apart: Vec<&str> = self.local.lib.apart(&first).iter().map(|v| v.id.as_str()).collect();
        if !videos.iter().all(|v| apart.contains(&v.as_str())) { return Err("these are of a show already".into()); }
        let named = Parsed { title: name.to_string(), ..Default::default() };
        let show = match self.local.lib.find_title(Kind::Show, &named) {
            Some(t) => t.id.clone(),
            None => {
                self.change_title(b, &first, |t| {
                    t.name = name.to_string();
                    (t.year, t.tmdb, t.unmatched) = (None, None, false);
                })?;
                // looked up anew, by the name it has now
                self.set_details(b, &first, Details { looked: 0, found: None })?;
                first
            }
        };
        for id in videos {
            let was = self.local.lib.videos.get(id).ok_or("no such episode")?.clone();
            let v = self.change_here(b, &video_name(id), &was, |v: &mut Video| {
                if v.title != show { v.from = Some(std::mem::replace(&mut v.title, show.clone())); }
                v.parsed.title = name.to_string();
            })?;
            self.local.lib.videos.insert(id.clone(), v);
        }
        self.follow();
        self.save()?;
        Ok(show)
    }

    // Where the person stopped goes with an episode to the show it is in now,
    // whoever put it there: a place is found by its title, and only they can
    // read theirs
    fn follow(&mut self) {
        let mut moved: Vec<(String, String, Place)> = Vec::new();
        for (title, r) in &self.local.records {
            for (video, p) in &r.places {
                let Some(now) = self.local.lib.videos.get(video).map(|v| &v.title).filter(|t| *t != title) else { continue };
                let there = self.local.records.get(now).and_then(|r| r.places.get(video));
                if there.is_none_or(|t| progress::later(t, p) != t) { moved.push((now.clone(), video.clone(), p.clone())); }
            }
        }
        for (title, video, p) in moved {
            self.local.records.entry(title.clone()).or_default().places.insert(video, p);
            self.local.unsent.insert(title);
        }
    }

    // What a person changed of a record as this device has it (`was`), with no
    // box asked: made on the version this device read, so that one written
    // elsewhere since is joined with it when it is read. Where that is here
    // already, their change comes on top of it. `f` may be asked more than once
    fn change_here<T: Serialize + DeserializeOwned + Clone + PartialEq>(&mut self, b: &dyn Blobs, name: &str, was: &T, f: impl FnMut(&mut T)) -> Result<T, String> {
        self.change_as(b, name, was, f, true)
    }
    // the same, by a person or by the app itself
    fn change_as<T: Serialize + DeserializeOwned + Clone + PartialEq>(&mut self, b: &dyn Blobs, name: &str, was: &T, mut f: impl FnMut(&mut T), person: bool) -> Result<T, String> {
        let bytes = |v: &T| serde_json::to_vec(v).map_err(|e| e.to_string());
        let read = |x: &[u8]| serde_json::from_slice::<T>(x).map_err(|e| format!("{name} cannot be read, so it is kept: {e}"));
        let mut mine = was.clone();
        f(&mut mine);
        let (stamp, now) = b.change(name, record::join, self.local.stamps.get(name).map(String::as_str), &bytes(was)?, &bytes(&mine)?, person)?;
        let now = read(&now)?;
        // the next change is made on this one; unknown, storage's list says it
        match stamp {
            Some(s) => self.local.stamps.insert(name.to_string(), s),
            None => self.local.stamps.remove(name),
        };
        let mut on_top = now.clone();
        f(&mut on_top);
        if on_top == now { return Ok(now); }
        let now = b.update_here(name, record::join, &mut |there| {
            let mut v = there.map_or_else(|| Ok(on_top.clone()), read)?;
            f(&mut v);
            bytes(&v).map(Some)
        })?;
        read(&now.ok_or("it is no longer in the library")?)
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
            if !self.local.lib.videos.contains_key(&id) || !record::there(b, &video_name(&id))? { continue; }
            let v: Video = record::change(b, &video_name(&id), |v: &mut Video| {
                (v.tracks, v.duration_ms) = (p.tracks.clone(), p.duration_ms);
            })?;
            self.local.lib.videos.insert(id, v);
        }
        self.save()
    }

    /// Videos added before their own subtitles could be read, at most
    /// `most`: what `read_words` needs to read them with nothing held.
    pub fn wordless(&self, most: usize) -> Vec<Wordless> {
        self.local.lib.videos.values()
            .filter(|v| is_wordless(v))
            .take(most)
            .map(Wordless::of)
            .collect()
    }

    /// One of them, when it is: the film being watched does not wait its turn.
    pub fn wordless_one(&self, id: &str) -> Option<Wordless> {
        self.local.lib.videos.get(id).filter(|v| is_wordless(v)).map(Wordless::of)
    }

    /// What `read_words` read, kept with its video as an import keeps it: a
    /// subtitle's words first, then the entry naming them.
    pub fn set_words(&mut self, b: &dyn Blobs, id: &str, words: Words) -> Result<(), String> {
        Self::writable(b)?;
        let had: Vec<(String, String)> = match self.local.lib.videos.get(id) { Some(v) if is_wordless(v) => v.subtitles.clone(), _ => return Ok(()) };
        // one of several kept already is not kept twice
        let known: Vec<Vec<u8>> = had.iter().map(|s| self.disk.get(&s.1).map_or_else(|| b.get(&s.1), Ok)).collect::<Result<_, _>>()?;
        let mut found = Vec::new();
        let new = words.read.iter().filter(|w| w.1.len() <= commonty_movies_core::subtitles::MOST_FILE && !known.iter().any(|k| k == w.1.as_bytes()));
        for (n, (lang, text)) in (had.len()..32).zip(new) {
            b.put(&subtitle_name(id, n), text.as_bytes())?;
            let _ = self.disk.put(&subtitle_name(id, n), text.as_bytes());
            found.push((lang.clone(), subtitle_name(id, n)));
        }
        let v: Video = record::change(b, &video_name(id), |v: &mut Video| {
            for f in &found { if !v.subtitles.iter().any(|s| s.1 == f.1) { v.subtitles.push(f.clone()); } }
            v.unread.retain(|u| !old_reason(&u.1));
            for u in &words.unread { if !v.unread.contains(u) { v.unread.push(u.clone()); } }
        })?;
        self.local.lib.videos.insert(id.to_string(), v);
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
        if !ok(&p.sound) { return Err("not a soundtrack choice".into()); }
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
        // this device's own copy first (kept at import, or at the first read
        // here of one that came from another device); storage only after
        if let Some(text) = self.disk.get(name).filter(|t| t.len() <= commonty_movies_core::subtitles::MOST_FILE) {
            return Ok((lang.clone(), String::from_utf8_lossy(&text).into_owned()));
        }
        let text = b.get(name)?;
        if text.len() > commonty_movies_core::subtitles::MOST_FILE { return Err("a subtitle too large".into()); }
        let _ = self.disk.put(name, &text);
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
    fn downloads_mut(&mut self) -> &mut BTreeMap<String, Download> { &mut self.local.downloads }

    /// Begin keeping a video here (its parts come with `download_part`).
    /// `copy`: the phone-friendly copy, when there is one, rather than the
    /// original.
    pub fn download_start(&mut self, video: &str, copy: bool, now: i64) -> Result<Download, String> {
        let v = self.local.lib.videos.get(video).ok_or("no such video")?;
        let content = match (&v.copy, copy) { (Some(c), true) => c.clone(), _ => v.content.clone() };
        let d = self.local.downloads.entry(video.to_string()).or_insert(Download { at: now, content: content.clone(), size: v.size, ..Default::default() });
        if d.content != content { *d = Download { at: now, content, size: v.size, ..Default::default() }; }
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
            self.local.unsent.remove(&title);
            self.save()?;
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

    /// This record of the title reached the person's own storage. Changed
    /// here since, it stays marked: that change is not there yet.
    pub fn sent(&mut self, title: &str, r: &Record) -> Result<(), String> {
        if self.local.records.get(title) == Some(r) && self.local.unsent.remove(title) { self.save()?; }
        Ok(())
    }

    /// Send every title marked not sent; how many were sent. One that fails
    /// stays marked, and the others are still tried.
    pub fn send_unsent(&mut self, mine: &Mine) -> Result<usize, String> {
        let mut sent = 0;
        for title in self.unsent() {
            match self.store_record(mine, &title) {
                Ok(()) => { self.local.unsent.remove(&title); self.save()?; sent += 1; }
                Err(e) => eprintln!("movies: the record of {title} not sent yet: {e}"),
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
        mine.0.update_here(name.as_str(), record::join_progress, &mut |there| {
            let merged = match there {
                Some(b) => r.merge(&serde_json::from_slice::<Record>(b).map_err(|e| format!("this title's record cannot be read, so it is kept: {e}"))?),
                None => r.clone(),
            };
            serde_json::to_vec(&merged).map(Some).map_err(|e| e.to_string())
        }).map(drop)
    }

    /// The person's rating, kept here at once as a place is: what their own
    /// storage does not take now (offline) is sent with the next sync.
    pub fn rate(&mut self, mine: &Mine, title: &str, stars: Option<u8>, now: i64) -> Result<(), String> {
        if !self.local.lib.titles.contains_key(title) { return Err("no such title".into()); }
        self.local.records.entry(title.to_string()).or_default().rate(stars, now)?;
        self.kept_here(mine, title)
    }

    // a record changed here: marked, kept, and sent now if storage takes it
    fn kept_here(&mut self, mine: &Mine, title: &str) -> Result<(), String> {
        self.local.unsent.insert(title.to_string());
        self.save()?;
        self.send_unsent(mine).map(drop)
    }

    /// On My list or not, kept as a rating is.
    pub fn list(&mut self, mine: &Mine, title: &str, on: bool, now: i64) -> Result<(), String> {
        if !self.local.lib.titles.contains_key(title) { return Err("no such title".into()); }
        self.local.records.entry(title.to_string()).or_default().list(on, now);
        self.kept_here(mine, title)
    }

    // A record goes only to the person's own storage, under the one name
    // `progress::personal` makes (proofs/model/Movies/Progress.lean).
    fn store_record(&self, mine: &Mine, title: &str) -> Result<(), String> {
        let (name, r) = self.record_of(title)?;
        Self::store_record_as(mine, &name, r)
    }

    pub fn trash(&mut self, b: &dyn Blobs, title: &str, now: i64) -> Result<(), String> {
        Self::writable(b)?;
        let was = self.local.lib.titles.get(title).ok_or("no such title")?.clone();
        let t = self.change_here(b, &title_name(title), &was, |t: &mut Title| t.trashed = Some(now))?;
        self.local.lib.titles.insert(title.to_string(), t);
        self.change_videos(b, title, |v| {
            v.trashed.get_or_insert(now);
        })
    }
    pub fn restore(&mut self, b: &dyn Blobs, title: &str) -> Result<(), String> {
        Self::writable(b)?;
        let was = self.local.lib.titles.get(title).ok_or("no such title")?.clone();
        // the videos that went with the title, and not one trashed alone
        let when = was.trashed;
        let t = self.change_here(b, &title_name(title), &was, |t: &mut Title| t.trashed = None)?;
        self.local.lib.titles.insert(title.to_string(), t);
        self.change_videos(b, title, |v| {
            if v.trashed == when { v.trashed = None; }
        })
    }
    // Every video of a title changed, each written alone. One another device
    // deleted leaves the library here too; one that fails stops none after it
    fn change_videos(&mut self, b: &dyn Blobs, title: &str, mut f: impl FnMut(&mut Video)) -> Result<(), String> {
        let mut failed = None;
        for id in self.videos_of(title) {
            let (name, was) = (video_name(&id), self.local.lib.videos[&id].clone());
            match self.change_here(b, &name, &was, &mut f) {
                Ok(v) => { self.local.lib.videos.insert(id, v); }
                Err(e) => match b.list(&name) {
                    Ok(l) if l.is_empty() => {
                        self.local.lib.videos.remove(&id);
                        self.local.stamps.remove(&name);
                        self.freed.insert(name);
                    }
                    _ => { failed.get_or_insert(e); }
                },
            }
        }
        self.save()?;
        failed.map_or(Ok(()), Err)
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
                if held && self.local.stamps.get(&name) == Some(&stamp) && !self.local.again.as_ref().is_some_and(|a| a.contains(&name)) { continue; }
                let bytes = match b.get(&name) {
                    Ok(bytes) => bytes,
                    Err(e) => { eprintln!("movies: {name} not read: {e}"); whole = false; continue; }
                };
                let read = if prefix == "movies/t/" {
                    serde_json::from_slice::<Title>(&bytes).ok().filter(|t| t.id == id).map(|t| self.local.lib.titles.insert(id, t)).is_some()
                } else {
                    serde_json::from_slice::<Video>(&bytes).ok().filter(|v| v.id == id).map(|v| self.local.lib.videos.insert(id, v)).is_some()
                };
                if read { self.taken(name, stamp); } else { whole = false; }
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
        let mut whole = self.catch_up(b)?;
        let days = self.trash_days();
        // a file that goes only because its title is in Trash: storage is read
        // once more, so the title is read after the file (a restore writes the
        // title first), and it stays if any record could not be read
        if self.local.lib.expired(now, days).iter().any(|v| v.trashed.is_none()) { whole = self.catch_up(b)? && whole; }
        let gone: Vec<Video> = self.local.lib.expired(now, days).into_iter().filter(|v| whole || v.trashed.is_some()).cloned().collect();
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
                if name.starts_with("movies/s/") { self.disk.remove(name); }
            }
            done.push(name.clone());
        }
        if !done.is_empty() {
            record::change(b, MARKS, |m: &mut BTreeMap<String, i64>| m.retain(|n, _| !done.contains(n)))?;
        }
        Ok(())
    }

    /// The titles TMDB should be asked about now (movies.md, Metadata).
    pub fn due(&self, now: i64) -> Vec<&Title> {
        self.local.lib.titles().filter(|t| !t.unmatched && self.local.lib.videos_of(&t.id).next().is_some() && meta::due(self.local.details.get(&t.id), now)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // of a library an older version kept every title and video is read once
    // more, and only once; what each was read as stays known meanwhile
    #[test]
    fn a_library_kept_by_an_older_version_is_read_again_once() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Movies::open(dir.path(), [1; 32], [2; 32], "me").unwrap();
        let stamps: BTreeMap<_, _> = ["movies/t/a", "movies/v/b", "movies/m/a"].map(|n| (n.to_string(), "1.1".to_string())).into();
        let mut kept = serde_json::to_value(Local { stamps: stamps.clone(), ..Default::default() }).unwrap();
        kept.as_object_mut().unwrap().remove("again").unwrap();
        open().disk.put(STATE, &serde_json::to_vec(&kept).unwrap()).unwrap();
        let mut m = open();
        assert_eq!(m.local.stamps, stamps);
        assert_eq!(m.local.again, Some(["movies/t/a", "movies/v/b"].map(String::from).into()));
        for n in ["movies/t/a", "movies/v/b"] { m.taken(n.into(), "1.1".into()); }
        m.save().unwrap();
        assert_eq!(open().local.again, Some(Default::default()));
    }
}
