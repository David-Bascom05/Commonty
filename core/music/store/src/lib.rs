//! Music on a device (docs/design/music.md). A library lives in its space's
//! storage under "music/"; this device keeps a sealed index of it (tracks,
//! lyrics, look-ups, covers), so the library draws with no network, and
//! under a cache key of its own the downloads, the smart cache and the
//! opening seconds of the tracks likely next. Each person's playlists,
//! marks, history, queue and settings live in their own storage (`Mine`),
//! never in a library's.
//!
//! In the library's storage (names only through `commonty_music_core::names`):
//!   music/t/<id>        a track entry (`Entry`: the track, Trash, its writer)
//!   music/l/<id>        its lyrics (`StoredLyrics`)
//!   music/m/<mbid>      what MusicBrainz said
//!   music/art/<name>    a picture, at the size it is drawn
//!   music/o/<content>   an original, as it came, behind photos' kept header
//!   music/c/<content>   its small copy (Opus, made by the importing device)
//!   music/settings      the library's settings
//! In the person's own storage:
//!   music/p/pl/<id>, music/p/marks/<space>, music/p/h/<device>/<month>,
//!   music/p/queue, music/p/settings  (mine.rs)
mod here;
pub use here::Kept;
mod fingerprint;
mod kept;
pub mod mine;

use commonty_music_core::access::{self, Rung};
use commonty_music_core::entry::{Loud, Track, TrackRef};
use commonty_music_core::history::{self, Play};
use commonty_music_core::names::{self, Kind, Library, Personal};
use commonty_music_core::rights::{self, Action, Rights, Standing, Version};
use commonty_music_core::tags::{self, Tags};
use commonty_storage_media::cache::{Disk, Memory};
pub use commonty_storage_media::{kept::sized, Blobs};
use mine::{Covers, Free, FreeSong, Folder, Folders, Item, Mark, Marks, Place, Played, Playlist, Queue, Record, Saved, Servers, Settings, Source, Sub, Subscriptions};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Storage is read in whole blocks of this size, at offsets its multiples,
/// whatever the player asked for (T2: a read shows no more than which block).
pub const READ: u64 = 1 << 20;
/// The most of a track one range returns; the player asks again for more.
pub const MOST_READ: u64 = 4 << 20;
/// A download's or the smart cache's part, sealed alone on this device.
pub const PART: u64 = 4 << 20;
/// How old this device's view of storage may be when it writes.
pub const LAG: i64 = 86_400;
pub const TRASH_DAYS: u32 = 30;
/// How long a Trash-due mark waits before the clean-up frees (music.md, Trash).
pub const GRACE: i64 = 7 * 86_400;
/// How long what a person emptied from Trash waits before it is freed: a device that was away for
/// some weeks still brings its word on a song in time.
pub const EMPTIED_HOLD: i64 = 30 * 86_400;
/// A mark dated this far past now is a clock that disagrees: nothing is freed.
pub const CLOCK_DOUBT: i64 = 86_400;
/// The smart cache's cap on a phone unless the person sets one.
pub const CACHE_PHONE: u64 = 2 << 30;
/// The service's name in a shared namespace, and its family library's thing.
pub const SERVICE: &str = "music";
/// Its name in an access record, which has a later kind by its number (accounts.md, The access record)
pub const KIND: &str = "kind-5";

/// Downloads' cap unless the person sets one: a tenth of the free space.
pub fn download_cap(free: u64) -> u64 { free / 10 }

/// An organisation's family library: one per record, its thing derived from
/// the record as Movies' is, its key set made by an `Open` change.
pub fn family_thing(record: &[u8; 32]) -> String { hex_of(&blake3::derive_key("commonty music family library v1", record)) }

/// The organisation's change that starts Music in its space.
pub fn open_change() -> serde_json::Value { serde_json::json!({"do": "open", "service": KIND}) }

/// The person's own storage: playlists, marks, history, the queue and
/// settings go only here.
pub struct Mine<'a>(pub &'a dyn Blobs);

/// A record of the person's own that devices join: what it is made of is checked
/// before it is believed, and two of it make one.
trait Joinable: Serialize + serde::de::DeserializeOwned + Clone {
    fn fits(&self) -> bool;
    fn joined(&self, other: &Self) -> Self;
}
macro_rules! own {
    ($t:ty, $fits:expr) => {
        impl Joinable for $t {
            fn fits(&self) -> bool { ($fits)(self) }
            fn joined(&self, other: &Self) -> Self { self.merge(other) }
        }
    };
}
own!(Subscriptions, Subscriptions::valid);
own!(Servers, Servers::valid);
own!(Folders, Folders::valid);
own!(Saved, Saved::valid);
own!(Free, Free::valid);
own!(Playlist, Playlist::valid);
own!(Marks, Marks::valid);
own!(Queue, Queue::valid);
own!(Settings, |_: &Settings| true);
own!(Covers, |_: &Covers| true);

// two versions of a record, joined, as storage folds conflict copies (none if a side is not the record)
fn join_of<T: Joinable>(_base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let (a, b): (T, T) = (serde_json::from_slice(a).ok()?, serde_json::from_slice(b).ok()?);
    if !a.fits() || !b.fits() { return None; }
    serde_json::to_vec(&a.joined(&b)).ok()
}

fn join_history(_base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    Some(history::encode(&history::merge(&history::decode(a)?, &history::decode(b)?)))
}

// how the copies of one of the person's own records are joined, by its name
fn join_for(name: &str) -> Option<commonty_storage::merged::Join> {
    if name == Personal::podcasts().as_str() { Some(join_of::<Subscriptions>) }
    else if name == Personal::servers().as_str() { Some(join_of::<Servers>) }
    else if name == Personal::folders().as_str() { Some(join_of::<Folders>) }
    else if name == Personal::saved().as_str() { Some(join_of::<Saved>) }
    else if name == Personal::free().as_str() { Some(join_of::<Free>) }
    else if name == Personal::queue().as_str() { Some(join_of::<Queue>) }
    else if name == Personal::settings().as_str() { Some(join_of::<Settings>) }
    else if name == Personal::covers().as_str() { Some(join_of::<Covers>) }
    else if name.starts_with("music/p/pl/") { Some(join_of::<Playlist>) }
    else if name.starts_with("music/p/marks/") { Some(join_of::<Marks>) }
    else if name.starts_with("music/p/h/") { Some(join_history) }
    else { None }
}

const COPY: &str = " (conflict from ";

/// A track entry as stored: the track, whether it is in Trash (since when),
/// and who wrote this version at which position of the access record.
/// Storage signs the object with the writer's device key (storage.md,
/// Signed entries); the rights are folded over these on every device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub track: Track,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed: Option<i64>,
    pub writer: String,
    pub position: u64,
    /// freed from Trash by an owner: the entry's last version, kept so no
    /// device takes a missing object for a removal
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub freed: bool,
    /// the hash of the file's own lyrics as the add stored them: only those
    /// come with the add right; any other lyrics are an edit
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_lyrics: Option<String>,
    /// how many times the tags were changed, and Trash was entered or left,
    /// as the writer last read them: two versions of one entry that storage
    /// kept side by side are merged field by field, the higher count winning
    /// each (`merge_entries`)
    #[serde(default, skip_serializing_if = "is_zero")]
    pub edit_rev: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub trash_rev: u64,
}

fn is_zero(n: &u64) -> bool { *n == 0 }

/// Two versions of one entry (a copy storage kept beside the path's) as one:
/// the tags of the one changed more, the Trash state of the one that changed
/// it more, a cover or small copy when either has one, lyrics when either
/// has. Everything else is the later version's (by position, then writer).
/// Never a tombstone: those are taken one at a time, from owners.
pub fn merge_entries(a: &Entry, b: &Entry) -> Entry {
    let key = |e: &Entry| (e.position, e.writer.clone(), serde_json::to_string(&e.track.edited).unwrap_or_default());
    let (older, newer) = if key(a) <= key(b) { (a, b) } else { (b, a) };
    let mut m = newer.clone();
    let tags = |x: &Entry| (x.edit_rev, serde_json::to_string(&x.track.edited).unwrap_or_default());
    let pick = if tags(a) >= tags(b) { a } else { b };
    m.track.edited = pick.track.edited.clone();
    m.edit_rev = a.edit_rev.max(b.edit_rev);
    let trash = |x: &Entry| (x.trash_rev, x.trashed);
    let pick = if trash(a) >= trash(b) { a } else { b };
    m.trashed = pick.trashed;
    m.trash_rev = a.trash_rev.max(b.trash_rev);
    m.track.small = [&a.track.small, &b.track.small].into_iter().flatten().max().cloned();
    m.track.art = [&a.track.art, &b.track.art].into_iter().flatten().max().cloned();
    m.track.lyrics = a.track.lyrics || b.track.lyrics;
    m.added_lyrics = older.added_lyrics.clone().or(newer.added_lyrics.clone());
    m
}

/// The hash an entry keeps of lyrics written with its add.
pub fn lyrics_hash(l: &StoredLyrics) -> String { hex_of(blake3::hash(&serde_json::to_vec(l).unwrap_or_default()).as_bytes()) }

/// Lyrics, look-ups and the library's settings as stored: the body, and who
/// wrote it at which record position, folded by the rights as entries are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed<T> {
    pub body: T,
    pub writer: String,
    pub position: u64,
}

/// How long this device's view of the access record may be old and still
/// fold a shared library's versions (as storage's `LAG` for writing):
/// storage gives no ingest position of its own yet, so a version's is the
/// newest position this device knew when it first saw it, and an old view
/// would take a version as of a stale record.
pub const RECORD_LAG: i64 = 86_400;

/// Lyrics kept with a track (`music/l/<id>`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredLyrics {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plain: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synced: Vec<(u32, String)>,
}

/// The library's own settings (`music/settings`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibrarySettings {
    /// small copies are made at import (Quality's library-wide switch)
    #[serde(default = "yes")]
    pub small_copies: bool,
}
fn yes() -> bool { true }
impl Default for LibrarySettings {
    fn default() -> LibrarySettings { LibrarySettings { small_copies: true } }
}

/// Which stored copy of a track: the original or the small copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Original,
    Small,
}

/// A version not taken, for the window to say who tried what.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    pub track: String,
    pub writer: String,
    pub position: u64,
    pub action: Action,
}
const MOST_REFUSED: usize = 1000;

// a version taken, and the record position this device knew when it first
// saw it (storage gives no ingest position of its own yet: `RECORD_LAG`)
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Taken {
    entry: Entry,
    ingested: u64,
}

// the same for lyrics, look-ups and the settings
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Held<T> {
    signed: Signed<T>,
    ingested: u64,
}

/// A stored copy kept whole on this device for playing offline, in parts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Download {
    /// the stored object and its length, kept header included
    pub object: String,
    pub size: u64,
    pub done: bool,
    pub at: i64,
    /// the albums and playlists that asked for it; it goes with the last
    pub groups: BTreeSet<String>,
}

/// A stored copy the smart cache holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cached {
    pub size: u64,
    /// when a track of it last played: least recently played goes first
    pub played: i64,
    pub tracks: BTreeSet<String>,
    /// kept only while it is in the queue (Jamendo's terms)
    pub queue_only: bool,
}

/// What a smart-cache request says of its track.
#[derive(Clone, Copy, Debug, Default)]
pub struct CacheAsk {
    /// a Jamendo track: never cached past the queue
    pub jamendo: bool,
    pub in_queue: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Own {
    #[serde(default)]
    playlists: BTreeMap<String, Playlist>,
    #[serde(default)]
    marks: BTreeMap<String, Marks>,
    // each device's month, by its object's name
    #[serde(default)]
    history: BTreeMap<String, Vec<Play>>,
    #[serde(default)]
    queue: Option<Queue>,
    #[serde(default)]
    subscriptions: Subscriptions,
    #[serde(default)]
    servers: Servers,
    #[serde(default)]
    folders: Folders,
    #[serde(default)]
    saved: Saved,
    #[serde(default)]
    free: Free,
    #[serde(default)]
    settings: Settings,
    #[serde(default)]
    covers: Option<Covers>,
}

/// A view of the library kept aside (`Music::before`).
pub struct Before(Local);
impl Before {
    /// The song an object names, as it stood; None for any other object
    pub fn of(&self, name: &str) -> Option<String> {
        let (Kind::Track, id, false) = names::parse_copy(name)? else { return None };
        serde_json::to_string(&self.0.tracks.get(id)?.entry).ok()
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Local {
    tracks: BTreeMap<String, Taken>,
    #[serde(default)]
    refused: Vec<Refused>,
    #[serde(default)]
    details: BTreeMap<String, Held<serde_json::Value>>,
    #[serde(default)]
    lyrics: BTreeMap<String, Held<StoredLyrics>>,
    // each object's stamp when last read, the library's and the person's
    #[serde(default)]
    stamps: BTreeMap<String, String>,
    #[serde(default)]
    mine_stamps: BTreeMap<String, String>,
    // READS of the version that wrote those stamps; one before it drops this
    #[serde(default)]
    reads: u32,
    // keyed fingerprints of originals, for storing the same bytes once
    #[serde(default)]
    prints: BTreeMap<String, String>,
    #[serde(default)]
    settings: Option<Held<LibrarySettings>>,
    #[serde(default)]
    own: Own,
    #[serde(default)]
    downloads: BTreeMap<String, Download>,
    #[serde(default)]
    cached: BTreeMap<String, Cached>,
    // when this device first saw each Trash-due mark (music/gone/<id>): a
    // mark is freed on only after a week by its own date and by this one
    #[serde(default)]
    seen_marks: BTreeMap<String, i64>,
    // what a person emptied from Trash, on any device: each track with the
    // Trash time it was emptied for. Put back or in Trash again, it is not emptied
    #[serde(default)]
    emptied: BTreeMap<String, i64>,
    // originals whose song some device freed: any of them may be gone from storage
    #[serde(default)]
    freed_files: BTreeSet<String>,
    // those of them that a song still names and storage does not have: such a song is not
    // shown, and a device that holds the file whole stores it again (`lost_files`)
    #[serde(default)]
    lost: BTreeSet<String>,
    // entries in storage that could not be read when last looked at. Nothing is freed while
    // there is one (it may name any file), and it is read again each time
    #[serde(skip)]
    unread: BTreeSet<String>,
}

/// Counted up with each new kind of record of the person's (`Own`): a version
/// without it stamps such an object as read and keeps nothing of it, so with
/// another count they are all read once more.
const READS: u32 = 2;

/// What `fetch` read from storage with nothing held.
pub struct Fetched {
    from: Snapshot,
    tracks: Vec<(String, String)>,
    lyrics: Vec<(String, String)>,
    details: Vec<(String, String)>,
    gone: Vec<(String, String)>,
    got: BTreeMap<String, Vec<u8>>,
    // the originals in storage, asked for once a song was freed
    originals: Option<BTreeSet<String>>,
    settings: Option<Vec<u8>>,
    mine: Vec<(String, String, Vec<u8>)>,
}

/// When a person's word is dated that replaces the one of `was`: later than
/// that, whatever this device's clock says, or the old one would stand
fn after(now: i64, was: Option<i64>) -> i64 { was.map_or(now, |was| now.max(was.saturating_add(1))) }

/// Where a refresh starts from: the stamps this device has read, and how
/// many changes it had made then.
#[derive(Clone)]
pub struct Snapshot { stamps: BTreeMap<String, String>, mine_stamps: BTreeMap<String, String>, changes: u64, freed: bool }

/// The word a mark (`music/gone/<id>`) ends with when a person emptied Trash.
const EMPTIED: &str = "emptied";
/// A mark's words: the time it was made, the Trash time it is for, and
/// whether a person emptied Trash.
fn mark_of(bytes: &[u8]) -> Option<(i64, i64, bool)> {
    let text = String::from_utf8_lossy(bytes);
    let mut it = text.split_whitespace();
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next() == Some(EMPTIED)))
}

const STATE: &str = "music/state";
/// Changes held back at most while saves are held (`Music::hold_saves`)
const HELD_EVERY: u64 = 200;

fn hex_of(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
fn random_id() -> Result<String, String> { Ok(hex_of(&commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?)) }
fn name(l: Option<Library>) -> Result<String, String> { l.map(|l| l.as_str().to_string()).ok_or_else(|| "not a name".into()) }
/// The key one stored object's parts are sealed under: made from the cache
/// key and the object's name, so holding it opens that object and no other
/// (T19), and a fresh cache key (T15) makes every older one open nothing.
fn part_key(cache_key: &[u8; 32], object: &str) -> [u8; 32] {
    *blake3::keyed_hash(&blake3::derive_key("commonty music part key v1", cache_key), object.as_bytes()).as_bytes()
}
fn part_name(object: &str, i: u64) -> String { format!("{object}#{i}") }
fn opening_name(object: &str) -> String { format!("{object}#h") }
fn block_name(object: &str, i: u64) -> String { format!("{object}@{i}") }

// a picture under its own name, once, and on this device
fn store_art(fp_key: &[u8; 32], disk: &Disk, b: &dyn Blobs, bytes: &[u8]) -> Result<String, String> {
    let n = hex_of(&blake3::keyed_hash(fp_key, &[b"music art ".as_slice(), bytes].concat()).as_bytes()[..12]);
    let object = name(Library::art(&n))?;
    if !disk.has(&object) { b.put(&object, bytes)?; }
    let _ = disk.put(&object, bytes);
    Ok(n)
}

/// Stores a file's bytes and its entry with no library held (`Music::adder`).
pub struct Adder {
    fp_key: [u8; 32],
    disk: Disk,
    me: String,
    position: u64,
    small_copies: bool,
    // what this device knows of storage is of today
    fresh: bool,
    /// how loud the song was measured to be, for its entry
    pub loud: Option<Loud>,
}

/// An add that is in storage, for `Music::added`.
pub struct Added {
    fp: String,
    entry: Entry,
    lyrics: Option<Signed<StoredLyrics>>,
}
impl Added {
    pub fn id(&self) -> &str { &self.entry.track.id }
    /// The object its entry is
    pub fn name(&self) -> Result<String, String> { name(Library::track(&self.entry.track.id)) }
}

impl Adder {
    /// These bytes' fingerprint, for `Music::holds`
    pub fn print(&self, bytes: &mut dyn Read) -> std::io::Result<String> {
        let mut fp = fingerprint::Hasher::new(&self.fp_key);
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = bytes.read(&mut buf)?;
            if n == 0 { return Ok(fingerprint::text(&fp.finish())); }
            fp.update(&buf[..n]);
        }
    }

    /// As `Music::add_file`; `same` answers `Music::holds`.
    #[allow(clippy::too_many_arguments)]
    pub fn store(&self, b: &dyn Blobs, open: &dyn Fn() -> std::io::Result<Box<dyn Read>>, read: &tags::Read, edited: Tags,
        small: Option<&dyn Fn() -> std::io::Result<Box<dyn Read>>>, now: i64, same: &dyn Fn(&str) -> Option<String>) -> Result<Added, String> {
        let io = |e: std::io::Error| e.to_string();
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
        // the same bytes once: only when the stored copy's own header (its
        // length and hash, read back) says they are the same; and never on an old view of
        // storage, where the song that names it may have been emptied since
        let same = same(&fp).filter(|_| self.fresh)
            .filter(|c| name(Library::original(c)).is_ok_and(|o| b.get_range(&o, 0, kept::HEAD as u64).is_ok_and(|h| h == head)));
        let content = match same {
            Some(c) => c,
            None => {
                let c = random_id()?;
                let mut body = std::io::Read::chain(std::io::Cursor::new(head), std::io::Read::take(open().map_err(io)?, len));
                b.put_reader(&name(Library::original(&c))?, &mut body)?;
                c
            }
        };
        let id = random_id()?;
        let mut t = Track::from_read(&id, &content, len, read, now);
        (t.edited, t.loud) = (edited, self.loud);
        if let Some(small) = small.filter(|_| self.small_copies) {
            Music::put_small_object(b, &content, small)?;
            t.small = Some(content.clone());
        }
        if let Some(p) = read.cover() { t.art = Some(store_art(&self.fp_key, &self.disk, b, &p.data)?); }
        let (mut added_lyrics, mut lyrics) = (None, None);
        if t.lyrics {
            let l = Signed { body: StoredLyrics { plain: read.lyrics.plain.clone(), synced: read.lyrics.synced.clone() }, writer: self.me.clone(), position: self.position };
            added_lyrics = Some(lyrics_hash(&l.body));
            Music::put_json(b, &name(Library::lyrics(&id))?, &l)?;
            lyrics = Some(l);
        }
        let entry = Entry { track: t, trashed: None, writer: self.me.clone(), position: self.position, freed: false, added_lyrics, edit_rev: 0, trash_rev: 0 };
        Music::put_json(b, &name(Library::track(&id))?, &entry)?;
        Ok(Added { fp, entry, lyrics })
    }
}

pub struct Music {
    // the index and pictures, under the device's own key
    disk: Disk,
    // downloads, the smart cache and openings, under the cache key
    // each stored object's parts are sealed under a key of their own, made
    // from this one (`part_key`), so a handle holds one file's key and no more
    cache_key: [u8; 32],
    parts_dir: PathBuf,
    art: Memory,
    // whole blocks read lately, decrypted, in memory only
    blocks: Memory,
    small_sizes: Mutex<BTreeMap<String, u64>>,
    fp_key: [u8; 32],
    /// the library's space ("me" for the person's own)
    space: String,
    lib: access::Library,
    me: String,
    position: u64,
    // when this device last read the access record (seconds)
    record_seen: i64,
    stale: bool,
    standing: Standing,
    local: Local,
    changes: AtomicU64,
    // writes of this device's state to its disk, and those a long run (an import) holds back: see `hold_saves`
    state_writes: AtomicU64,
    held: AtomicU64,
    holding: std::sync::atomic::AtomicBool,
}

impl Music {
    /// `lib` says whose library this is; `me` is the person's account.
    pub fn open(dir: &Path, key: [u8; 32], cache_key: [u8; 32], fp_key: [u8; 32], space: &str, lib: access::Library, me: &str) -> Result<Music, String> {
        if !names::ok_id(space) || !names::ok_id(me) { return Err("not a space".into()); }
        let disk = Disk::new(dir, key)?;
        let parts_dir = dir.join("parts");
        std::fs::create_dir_all(&parts_dir).map_err(|e| e.to_string())?;
        let mut local: Local = disk.get(STATE).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if local.reads != READS { local.mine_stamps.clear(); local.reads = READS; }
        let standing = Standing { role: None, rung: None, rights: Default::default() };
        Ok(Music { disk, cache_key, parts_dir, art: Memory::new(64 << 20), blocks: Memory::new(64 << 20), small_sizes: Default::default(), fp_key,
            space: space.into(), lib, me: me.into(), position: 0, record_seen: i64::MIN, stale: false, standing, local, changes: AtomicU64::new(0),
            state_writes: AtomicU64::new(0), held: AtomicU64::new(0), holding: std::sync::atomic::AtomicBool::new(false) })
    }

    /// Where the person stands in a shared library now, at the newest access
    /// record position this device knows, read at `seen`: what its own
    /// writes may do, and how fresh its view is for folding others'.
    pub fn set_standing(&mut self, position: u64, s: Standing, seen: i64) { (self.position, self.standing, self.record_seen) = (position, s, seen); }

    /// The record positions a refresh of a shared library asks after: those of
    /// what this device holds and of what was read.
    pub fn positions(&self, f: &Fetched) -> BTreeSet<u64> {
        #[derive(Deserialize)]
        struct At { position: u64 }
        let l = &self.local;
        let mut all: BTreeSet<u64> = l.tracks.values().flat_map(|t| [t.entry.position, t.ingested]).collect();
        all.extend(l.lyrics.values().flat_map(|h| [h.signed.position, h.ingested]));
        all.extend(l.details.values().flat_map(|h| [h.signed.position, h.ingested]));
        all.extend(l.settings.iter().flat_map(|h| [h.signed.position, h.ingested]));
        all.extend(f.got.values().filter_map(|b| Some(serde_json::from_slice::<At>(b).ok()?.position)));
        all.extend(f.settings.iter().filter_map(|b| Some(serde_json::from_slice::<At>(b).ok()?.position)));
        all.insert(self.position);
        all
    }

    /// This device's view of the library as it is now, for a change that may
    /// not reach a shared library.
    pub fn before(&self) -> Before { Before(self.local.clone()) }

    /// That change did not reach it: the view as it was, with what it had read
    /// till then. Anything that came since is read again at the next refresh.
    pub fn put_back(&mut self, b: Before) -> Result<(), String> {
        self.local = b.0;
        self.save()
    }

    /// Whether something a person emptied is due to be freed (`finish_emptied`).
    pub fn emptied_due(&self, now: i64) -> bool {
        self.may_free() && self.local.tracks.values().any(|t| !t.entry.freed && self.is_emptied(&t.entry)
            && self.local.seen_marks.get(&t.entry.track.id).is_some_and(|at| now.saturating_sub(*at) >= EMPTIED_HOLD))
    }

    /// The last refresh left a shared library's versions untaken: this
    /// device's view of the access record is older than `RECORD_LAG`.
    pub fn stale(&self) -> bool { self.stale }

    fn save(&self) -> Result<(), String> {
        self.changes.fetch_add(1, Ordering::SeqCst);
        // a long run of adds writes the whole state only every `HELD_EVERY` of them, not each time
        if self.holding.load(Ordering::SeqCst) && self.held.fetch_add(1, Ordering::SeqCst) + 1 < HELD_EVERY { return Ok(()); }
        self.write_state()
    }

    fn write_state(&self) -> Result<(), String> {
        self.held.store(0, Ordering::SeqCst);
        self.state_writes.fetch_add(1, Ordering::SeqCst);
        self.disk.put(STATE, &serde_json::to_vec(&self.local).map_err(|e| e.to_string())?)
    }

    /// For a long run of adds (an import of a whole folder): the state on this
    /// device's disk is written every `HELD_EVERY` changes and when `release_saves`
    /// ends it, not after each one, which for a big library is the whole list
    /// again each time. What is in storage is written at once, as ever; this
    /// device's own state is made again from it if the app ends in between.
    pub fn hold_saves(&self) { self.holding.store(true, Ordering::SeqCst); }

    /// The run is over: what was held is written.
    pub fn release_saves(&self) -> Result<(), String> {
        self.holding.store(false, Ordering::SeqCst);
        if self.held.load(Ordering::SeqCst) > 0 { self.write_state() } else { Ok(()) }
    }

    /// How many times this device's state was written to its disk.
    pub fn state_writes(&self) -> u64 { self.state_writes.load(Ordering::SeqCst) }

    // this object's parts on this device
    fn parts(&self, object: &str) -> Disk {
        // the directory was made at open; a failure here shows as a part missing
        Disk::new(&self.parts_dir, part_key(&self.cache_key, object)).unwrap_or_else(|_| Disk::new(&std::env::temp_dir(), [0; 32]).expect("temp dir"))
    }

    /// A kept track's file as the player reads it with this device locked
    /// or no storage at all: every part of the copy for `q` is here, sealed
    /// under that object's own key, which is all the handle holds. None
    /// unless the copy is a download or in the smart cache, and whole.
    pub fn offline_file(&self, track: &str, q: Quality) -> Option<OfflineFile> {
        let t = self.track(track)?;
        let object = match (q, &t.small) {
            (Quality::Small, Some(c)) => name(Library::small(c)).ok()?,
            _ => name(Library::original(&t.original)).ok()?,
        };
        self.whole(object)
    }

    // a stored object this device holds every part of
    fn whole(&self, object: String) -> Option<OfflineFile> {
        let size = self.local.downloads.get(&object).map(|d| d.size).or_else(|| self.local.cached.get(&object).map(|c| c.size))?;
        let parts = self.parts(&object);
        if !(0..size.div_ceil(PART)).all(|i| parts.has(&part_name(&object, i))) { return None; }
        Some(OfflineFile { dir: self.parts_dir.clone(), key: part_key(&self.cache_key, &object), object, size, last: Mutex::new(None) })
    }

    // one's own library is written whatever this device last heard: copies two
    // devices left are joined. A shared one folds others' rights, so it needs
    // a fresh view
    fn writable(&self, b: &dyn Blobs) -> Result<(), String> {
        if matches!(self.lib, access::Library::Personal(_)) { return Ok(()); }
        Self::fresh(b)
    }

    fn fresh(b: &dyn Blobs) -> Result<(), String> {
        match b.age() {
            Some(a) if a <= LAG => Ok(()),
            _ => Err("Music is catching up with your other devices; try again in a moment".into()),
        }
    }

    // this device's own writes follow the rights every device folds by
    fn may(&self, a: Action) -> Result<(), String> {
        let ok = match &self.lib {
            access::Library::Personal(owner) => *owner == self.me,
            access::Library::Shared(_) => rights::may(a, &self.me, &self.standing),
        };
        if ok { Ok(()) } else { Err("you may not do that in this library".into()) }
    }

    fn may_free(&self) -> bool {
        match &self.lib {
            access::Library::Personal(owner) => *owner == self.me,
            access::Library::Shared(_) => self.standing.rung == Some(Rung::Owner),
        }
    }

    pub fn space(&self) -> &str { &self.space }

    /// The library's tracks, Trash left out: what the screens draw, from
    /// this device alone.
    pub fn tracks(&self) -> impl Iterator<Item = &Track> {
        self.local.tracks.values().filter(|t| t.entry.trashed.is_none() && !t.entry.freed && !self.is_lost(&t.entry)).map(|t| &t.entry.track)
    }
    fn is_lost(&self, e: &Entry) -> bool { self.local.lost.contains(&e.track.original) }
    pub fn track(&self, id: &str) -> Option<&Track> { self.entry(id).map(|e| &e.track) }
    pub fn entry(&self, id: &str) -> Option<&Entry> { self.local.tracks.get(id).map(|t| &t.entry).filter(|e| !e.freed) }
    /// Albums and artists, grouped on this device.
    pub fn grouped(&self) -> commonty_music_core::group::Grouped { commonty_music_core::group::group(self.tracks()) }
    /// What is in Trash, and since when.
    pub fn trash(&self) -> Vec<(&Track, i64)> {
        self.local.tracks.values().filter(|t| !t.entry.freed && !self.is_emptied(&t.entry) && !self.is_lost(&t.entry)).filter_map(|t| Some((&t.entry.track, t.entry.trashed?))).collect()
    }
    fn is_emptied(&self, e: &Entry) -> bool { e.trashed.is_some() && self.local.emptied.get(&e.track.id).copied() == e.trashed }
    /// Versions written against the library's rights and not taken, newest last.
    pub fn refused(&self) -> &[Refused] { &self.local.refused }
    pub fn lyrics(&self, track: &str) -> Option<&StoredLyrics> { self.local.lyrics.get(track).map(|l| &l.signed.body) }
    pub fn details(&self, mbid: &str) -> Option<&serde_json::Value> { self.local.details.get(mbid).map(|d| &d.signed.body) }
    pub fn library_settings(&self) -> LibrarySettings { self.local.settings.as_ref().map(|s| s.signed.body.clone()).unwrap_or_default() }

    /// Take the library from storage (what changed since this device last
    /// looked), and the person's own records from theirs. `standing` says
    /// where a writer stood at a record position (the caller folds the
    /// accounts record; the store never reads it).
    pub fn refresh(&mut self, b: &dyn Blobs, mine: &Mine, standing: &dyn Fn(&str, u64) -> Standing, now: i64) -> Result<(), String> {
        let f = Self::fetch(self.snapshot(), b, mine)?;
        self.apply(f, standing, now)?;
        Ok(())
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut stamps = self.local.stamps.clone();
        // an entry looked at once and not taken, as by a version that could not read it, is read again
        // (in a shared library it may have been refused, which stands)
        if matches!(self.lib, access::Library::Personal(_)) {
            stamps.retain(|n, _| !matches!(names::parse_copy(n), Some((Kind::Track, id, _)) if !self.local.tracks.contains_key(id)));
        }
        Snapshot { stamps, mine_stamps: self.local.mine_stamps.clone(), changes: self.changes.load(Ordering::SeqCst), freed: self.local.tracks.values().any(|t| t.entry.freed) || !self.local.freed_files.is_empty() }
    }

    /// What changed in storage since `from`, read with nothing held. Only
    /// library names are read from the library; only `music/p/` from the
    /// person's own storage.
    pub fn fetch(from: Snapshot, b: &dyn Blobs, mine: &Mine) -> Result<Fetched, String> {
        let mut got = BTreeMap::new();
        let mut lists = Vec::new();
        for (prefix, kind) in [("music/t/", Kind::Track), ("music/l/", Kind::Lyrics), ("music/m/", Kind::LookedUp), ("music/gone/", Kind::Gone)] {
            // conflict copies too: storage keeps both versions of an object two devices changed at once
            let listed: Vec<(String, String)> = b.list(prefix)?.into_iter().filter(|(n, _)| names::parse_copy(n).is_some_and(|(k, _, _)| k == kind)).collect();
            for (n, stamp) in &listed {
                if from.stamps.get(n) == Some(stamp) { continue; }
                got.insert(n.clone(), b.get(n)?);
            }
            lists.push(listed);
        }
        // after the entries: an add stores its file before them
        let freed = from.freed || got.iter().any(|(n, x)| n.starts_with("music/t/") && serde_json::from_slice::<Entry>(x).is_ok_and(|e| e.freed));
        let originals = if freed { Some(b.list("music/o/")?.into_iter().map(|(n, _)| n).collect()) } else { None };
        let settings = b.get(Library::settings().as_str()).ok();
        let mut own = Vec::new();
        // copies two devices left of a record are joined into it first (as storage folds them);
        // one that cannot be joined stays where it is, is not read, and is tried again next time
        let listed = mine.0.list(names::PERSONAL_PREFIX)?;
        let bases: std::collections::BTreeSet<&str> = listed.iter().filter_map(|(n, _)| n.split_once(COPY).map(|p| p.0)).collect();
        let listed = if bases.is_empty() { listed } else {
            for base in bases {
                let Some(join) = join_for(base) else { continue };
                if let Err(e) = mine.0.update(base, join, &mut |_| Ok(None)) { eprintln!("music: {base} left as it is: {e}"); }
            }
            mine.0.list(names::PERSONAL_PREFIX)?
        };
        for (n, stamp) in listed {
            if n.contains(COPY) { continue; }
            if from.mine_stamps.get(&n) == Some(&stamp) { continue; }
            own.push((n.clone(), stamp, mine.0.get(&n)?));
        }
        let gone = lists.pop().unwrap_or_default();
        let details = lists.pop().unwrap_or_default();
        let lyrics = lists.pop().unwrap_or_default();
        let tracks = lists.pop().unwrap_or_default();
        Ok(Fetched { from, tracks, lyrics, details, gone, got, originals, settings, mine: own })
    }

    /// What `fetch` read, taken in. True when nothing of this library
    /// changed here since the read began; false when something did, and what
    /// was read is taken in all the same: an entry is merged field by field
    /// with what this device holds (the later change of each field stands),
    /// and nothing is removed, so the change is kept and what another device
    /// added is there at once, not at the next refresh. A shared
    /// library's versions are folded only with a fresh view of the access
    /// record (`RECORD_LAG`); else the last good state stays (`stale`). An
    /// object merely missing from storage keeps its last good version: only
    /// a signed tombstone removes.
    pub fn apply(&mut self, f: Fetched, standing: &dyn Fn(&str, u64) -> Standing, now: i64) -> Result<bool, String> {
        let current = f.from.changes == self.changes.load(Ordering::SeqCst);
        self.stale = matches!(self.lib, access::Library::Shared(_)) && now.saturating_sub(self.record_seen) > RECORD_LAG;
        if !self.stale {
            // each entry's copies together: the path's and any conflict copies
            let mut copies: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
            self.local.unread.clear();
            for (n, stamp) in f.tracks {
                let Some((_, id, _)) = names::parse_copy(&n) else { continue };
                let id = id.to_string();
                if let Some(b) = f.got.get(&n) {
                    match serde_json::from_slice::<Entry>(b).ok().filter(|e| e.track.id == id && names::ok_content(&e.track.original)) {
                        Some(e) => copies.entry(id).or_default().push(e),
                        None => {
                            self.local.stamps.remove(&n);
                            self.local.unread.insert(n);
                            continue;
                        }
                    }
                }
                self.local.stamps.insert(n, stamp);
            }
            for (id, list) in copies { self.take_copies(&id, list, standing); }
            if let Some(there) = f.originals { self.look_for_lost(&there); }
            let as_edit = |r: Rights| Rights { add: r.edit.clone(), edit: r.edit.clone(), delete: r.edit };
            for (n, stamp) in f.lyrics {
                let Some((_, id, _)) = names::parse_copy(&n) else { continue };
                let id = id.to_string();
                // lyrics come with a track this device took; read again later otherwise
                let Some(entry) = self.local.tracks.get(&id).map(|t| t.entry.clone()) else { continue };
                if let Some(l) = f.got.get(&n).and_then(|b| serde_json::from_slice::<Signed<StoredLyrics>>(b).ok()) {
                    let fits = l.body.plain.as_ref().map_or(0, String::len) <= tags::MAX_LYRICS && l.body.synced.len() <= commonty_music_core::lyrics::MAX_LINES;
                    if fits && !entry.freed {
                        let prev = self.local.lyrics.get(&id).cloned();
                        // the file's own lyrics, written by the add that brought the
                        // track (same writer and position), come with the add right;
                        // any other is an edit
                        let l = Held { signed: l, ingested: self.position };
                        let with_add = prev.is_none() && entry.added_lyrics.as_deref() == Some(lyrics_hash(&l.signed.body).as_str())
                            && entry.writer == l.signed.writer && entry.position == l.signed.position;
                        let keep = |r: Rights| r;
                        let narrow: &dyn Fn(Rights) -> Rights = if with_add { &keep } else { &as_edit };
                        if let Some(v) = self.fold_signed(&format!("lyrics {id}"), prev, l, standing, narrow) { self.local.lyrics.insert(id, v); }
                    }
                }
                self.local.stamps.insert(n, stamp);
            }
            for (n, stamp) in f.details {
                let Some((_, id, _)) = names::parse_copy(&n) else { continue };
                let id = id.to_string();
                if let Some(d) = f.got.get(&n).and_then(|b| serde_json::from_slice::<Signed<serde_json::Value>>(b).ok()) {
                    let d = Held { signed: d, ingested: self.position };
                    let prev = self.local.details.get(&id).cloned();
                    if let Some(v) = self.fold_signed(&format!("details {id}"), prev, d, standing, &as_edit) { self.local.details.insert(id, v); }
                }
                self.local.stamps.insert(n, stamp);
            }
            for (n, stamp) in f.gone {
                let Some((_, id, false)) = names::parse_copy(&n) else { continue };
                if let Some((_, trashed, true)) = f.got.get(&n).and_then(|b| mark_of(b)) {
                    self.local.emptied.insert(id.to_string(), trashed);
                    self.local.seen_marks.entry(id.to_string()).or_insert(now);
                }
                self.local.stamps.insert(n, stamp);
            }
            // the library's settings: owners and admins only
            let managers = |_: Rights| Rights { add: rights::Holders::Managers, edit: rights::Holders::Managers, delete: rights::Holders::Managers };
            if let Some(s) = f.settings.and_then(|b| serde_json::from_slice::<Signed<LibrarySettings>>(&b).ok()) {
                let s = Held { signed: s, ingested: self.position };
                let prev = self.local.settings.clone();
                if let Some(v) = self.fold_signed("settings", prev, s, standing, &managers) { self.local.settings = Some(v); }
            }
        }
        for (n, stamp, bytes) in f.mine {
            self.take_own(&n, &bytes);
            self.local.mine_stamps.insert(n, stamp);
        }
        self.save()?;
        Ok(current)
    }

    // the songs whose file a freeing took: `there`, the originals in storage
    fn look_for_lost(&mut self, there: &BTreeSet<String>) {
        let freed: BTreeSet<&str> = self.local.tracks.values().filter(|t| t.entry.freed).map(|t| t.entry.track.original.as_str())
            .chain(self.local.freed_files.iter().map(String::as_str)).collect();
        self.local.lost = self.local.tracks.values().filter(|t| !t.entry.freed).map(|t| &t.entry.track.original)
            .filter(|c| freed.contains(c.as_str()) && Library::original(c).is_some_and(|o| !there.contains(o.as_str()))).cloned().collect();
    }

    fn refuse(&mut self, track: &str, writer: String, position: u64, action: Action) {
        self.local.refused.push(Refused { track: track.into(), writer, position, action });
        let over = self.local.refused.len().saturating_sub(MOST_REFUSED);
        self.local.refused.drain(..over);
    }

    // A signed object other than an entry, folded on the last taken one,
    // with the rights `narrow` makes of the space's (an Edit for lyrics and
    // look-ups, owners and admins for the settings)
    fn fold_signed<T: Clone + PartialEq>(&mut self, what: &str, prev: Option<Held<T>>, new: Held<T>, standing: &dyn Fn(&str, u64) -> Standing,
        narrow: &dyn Fn(Rights) -> Rights) -> Option<Held<T>> {
        if prev.as_ref().is_some_and(|p| p.signed == new.signed) { return prev; }
        let as_version = |x: &Held<T>| Version { writer: x.signed.writer.clone(), position: x.signed.position, ingested: x.ingested, trashed: false, body: x.clone() };
        let versions: Vec<Version<Held<T>>> = prev.iter().map(as_version).chain([as_version(&new)]).collect();
        let narrowed = |w: &str, at: u64| { let mut st = standing(w, at); st.rights = narrow(st.rights); st };
        let folded = rights::fold(&self.lib, &versions, narrowed);
        for i in folded.ignored { self.refuse(what, i.writer, i.position, i.action); }
        folded.current.map(|v| v.body)
    }

    // An entry's versions, the path's and its conflict copies: each is judged
    // by the rights every device applies (a refused one is named and left
    // out), and those taken are merged field by field with what this device
    // held, so no device's change undoes another's. A tombstone is taken
    // alone, from an owner, as before
    fn take_copies(&mut self, id: &str, mut list: Vec<Entry>, standing: &dyn Fn(&str, u64) -> Standing) {
        // the same order on every device
        list.sort_by_key(|e| (e.position, e.writer.clone(), serde_json::to_string(e).unwrap_or_default()));
        let (freed, live): (Vec<Entry>, Vec<Entry>) = list.into_iter().partition(|e| e.freed);
        for e in freed { self.take(id, e, standing); }
        if live.is_empty() { return; }
        let tomb = self.local.tracks.get(id).filter(|t| t.entry.freed).map(|t| t.entry.trash_rev);
        let mut merged: Option<Entry> = self.local.tracks.get(id).filter(|t| !t.entry.freed).map(|t| t.entry.clone());
        let mut taken = 0;
        for e in live {
            if tomb.is_some_and(|rev| e.trash_rev <= rev) { continue; }
            let as_version = |t: Option<&Entry>, ing: u64| t.map(|x| Version { writer: x.writer.clone(), position: x.position, ingested: ing, trashed: x.trashed.is_some(), body: x.clone() });
            let versions: Vec<Version<Entry>> = as_version(self.local.tracks.get(id).map(|t| &t.entry), self.position).into_iter()
                .chain(as_version(Some(&e), self.position)).collect();
            let folded = rights::fold(&self.lib, &versions, standing);
            let refused = !folded.ignored.is_empty();
            for i in folded.ignored { self.refuse(id, i.writer, i.position, i.action); }
            if refused { continue; }
            merged = Some(match merged { Some(m) => merge_entries(&m, &e), None => e });
            taken += 1;
        }
        if taken > 0 { if let Some(m) = merged { self.take(id, m, standing); } }
    }

    // A changed entry, folded on what this device took before by the rights
    // every device applies (rights::fold): a refused version leaves the
    // last taken one, and is named. A tombstone (`freed`) is taken only from
    // an owner, as freeing is; after it, nothing more of that id but a
    // version whose Trash was changed since the one that was freed (put back
    // by a device that was away): the freeing did not know of it
    fn take(&mut self, id: &str, e: Entry, standing: &dyn Fn(&str, u64) -> Standing) {
        let prev = self.local.tracks.get(id).cloned();
        if prev.as_ref().is_some_and(|p| p.entry == e || (p.entry.freed && e.trash_rev <= p.entry.trash_rev)) { return; }
        let new = Taken { entry: e, ingested: self.position };
        if new.entry.freed {
            if prev.as_ref().is_some_and(|p| p.entry.trash_rev > new.entry.trash_rev) {
                self.local.freed_files.insert(new.entry.track.original);
                return;
            }
            let (at, floor) = (new.entry.position, prev.as_ref().map_or(0, |p| p.entry.position));
            let owner = match &self.lib {
                access::Library::Personal(o) => *o == new.entry.writer,
                access::Library::Shared(_) => at <= new.ingested && at >= floor
                    && [at, new.ingested].iter().all(|p| standing(&new.entry.writer, *p).rung == Some(Rung::Owner)),
            };
            if owner {
                self.local.freed_files.insert(new.entry.track.original.clone());
                self.local.tracks.insert(id.into(), new);
                self.local.lyrics.remove(id);
            } else {
                self.refuse(id, new.entry.writer, new.entry.position, Action::Trash);
            }
            return;
        }
        let as_version = |t: &Taken| Version { writer: t.entry.writer.clone(), position: t.entry.position, ingested: t.ingested, trashed: t.entry.trashed.is_some(), body: t.clone() };
        let versions: Vec<Version<Taken>> = prev.iter().map(as_version).chain([as_version(&new)]).collect();
        let folded = rights::fold(&self.lib, &versions, standing);
        for i in folded.ignored { self.refuse(id, i.writer, i.position, i.action); }
        match folded.current {
            Some(v) => { self.local.tracks.insert(id.into(), v.body); }
            None => { self.local.tracks.remove(id); }
        }
    }

    fn take_own(&mut self, n: &str, bytes: &[u8]) {
        let own = &mut self.local.own;
        if let Some(id) = n.strip_prefix("music/p/pl/") {
            if let Ok(p) = serde_json::from_slice::<Playlist>(bytes) {
                if p.id == id && p.valid() {
                    let m = match own.playlists.get(id) { Some(here) => here.merge(&p), None => p };
                    own.playlists.insert(id.into(), m);
                }
            }
        } else if let Some(space) = n.strip_prefix("music/p/marks/") {
            if let Ok(m) = serde_json::from_slice::<Marks>(bytes) {
                if names::ok_id(space) && m.valid() {
                    let merged = match own.marks.get(space) { Some(here) => here.merge(&m), None => m };
                    own.marks.insert(space.into(), merged);
                }
            }
        } else if let Some(rest) = n.strip_prefix("music/p/h/") {
            let ok = rest.split_once('/').and_then(|(d, m)| Personal::history(d, m)).is_some_and(|p| p.as_str() == n);
            if let (true, Some(lines)) = (ok, history::decode(bytes)) {
                let merged = history::merge(own.history.get(n).map_or(&[][..], Vec::as_slice), &lines);
                own.history.insert(n.into(), merged);
            }
        } else if n == Personal::podcasts().as_str() {
            if let Ok(s) = serde_json::from_slice::<Subscriptions>(bytes) {
                if s.valid() { own.subscriptions = own.subscriptions.merge(&s); }
            }
        } else if n == Personal::servers().as_str() {
            if let Ok(s) = serde_json::from_slice::<Servers>(bytes) {
                if s.valid() { own.servers = own.servers.merge(&s); }
            }
        } else if n == Personal::folders().as_str() {
            if let Ok(f) = serde_json::from_slice::<Folders>(bytes) {
                if f.valid() { own.folders = own.folders.merge(&f); }
            }
        } else if n == Personal::saved().as_str() {
            if let Ok(s) = serde_json::from_slice::<Saved>(bytes) {
                if s.valid() { own.saved = own.saved.merge(&s); }
            }
        } else if n == Personal::free().as_str() {
            if let Ok(s) = serde_json::from_slice::<Free>(bytes) {
                if s.valid() { own.free = own.free.merge(&s); }
            }
        } else if n == Personal::queue().as_str() {
            if let Ok(q) = serde_json::from_slice::<Queue>(bytes) {
                if q.valid() { own.queue = Some(match &own.queue { Some(here) => here.merge(&q), None => q }); }
            }
        } else if n == Personal::settings().as_str() {
            if let Ok(s) = serde_json::from_slice::<Settings>(bytes) { own.settings = own.settings.merge(&s); }
        } else if n == Personal::covers().as_str() {
            if let Ok(c) = serde_json::from_slice::<Covers>(bytes) { own.covers = Some(match &own.covers { Some(here) => here.merge(&c), None => c }); }
        }
    }

    // One of the person's own records, as every device writes it: read as storage holds it
    // (conflict copies joined in), made into what is written by `make` from what was read,
    // and written over it. A record that is there and cannot be read is an error and left as
    // it is, never taken as empty.
    fn write_own<T: Joinable>(mine: &Mine, name: &str, make: &dyn Fn(Option<T>) -> T) -> Result<T, String> {
        let mut out = None;
        mine.0.update(name, join_of::<T>, &mut |now| {
            let there = match now {
                Some(b) => Some(serde_json::from_slice::<T>(b).ok().filter(T::fits).ok_or_else(|| format!("{name} in your storage cannot be read, so it is left as it is"))?),
                None => None,
            };
            let new = make(there);
            if !new.fits() { return Err("not a record of this kind".to_string()); }
            let bytes = serde_json::to_vec(&new).map_err(|e| e.to_string())?;
            out = Some(new);
            Ok(Some(bytes))
        })?;
        out.ok_or_else(|| "nothing was written".to_string())
    }

    fn put_json<T: Serialize>(b: &dyn Blobs, name: &str, v: &T) -> Result<(), String> { b.put(name, &serde_json::to_vec(v).map_err(|e| e.to_string())?) }
    fn put_json_text(b: &dyn Blobs, name: &str, text: &str) -> Result<(), String> { b.put(name, text.as_bytes()) }

    fn write_entry(&mut self, b: &dyn Blobs, track: Track, trashed: Option<i64>) -> Result<(), String> {
        let added_lyrics = self.local.tracks.get(&track.id).and_then(|t| t.entry.added_lyrics.clone());
        self.write_entry_with(b, track, trashed, added_lyrics)
    }

    fn write_entry_with(&mut self, b: &dyn Blobs, track: Track, trashed: Option<i64>, added_lyrics: Option<String>) -> Result<(), String> {
        // revisions: one more for each of the tags and Trash that this write changes
        let (edit_rev, trash_rev) = match self.local.tracks.get(&track.id).map(|t| &t.entry) {
            Some(p) => (p.edit_rev + u64::from(p.track.edited != track.edited), p.trash_rev + u64::from(p.trashed.is_some() != trashed.is_some())),
            None => (0, 0),
        };
        let e = Entry { track, trashed, writer: self.me.clone(), position: self.position, freed: false, added_lyrics, edit_rev, trash_rev };
        let id = e.track.id.clone();
        Self::put_json(b, &name(Library::track(&id))?, &e)?;
        self.local.tracks.insert(id, Taken { entry: e, ingested: self.position });
        self.save()
    }

    fn refers(&self, content: &str) -> bool { self.local.tracks.values().any(|t| !t.entry.freed && t.entry.track.original == content) }

    fn signed<T>(&self, body: T) -> Signed<T> { Signed { body, writer: self.me.clone(), position: self.position } }
    fn held<T>(&self, signed: Signed<T>) -> Held<T> { Held { signed, ingested: self.position } }

    /// A picture into the library, named by a keyed hash of its bytes (the
    /// same cover once per album; a name a box learns nothing from), and
    /// kept on this device.
    pub fn put_art(&self, b: &dyn Blobs, bytes: &[u8]) -> Result<String, String> {
        store_art(&self.fp_key, &self.disk, b, bytes)
    }

    /// A picture: from this device, else storage, and kept here after
    /// (every cover drawn stays on the device).
    pub fn art(&self, b: &dyn Blobs, n: &str) -> Result<Arc<Vec<u8>>, String> {
        if let Some(a) = self.art_local(n) { return Ok(a); }
        let object = name(Library::art(n))?;
        let got = b.get(&object)?;
        let _ = self.disk.put(&object, &got);
        let a = Arc::new(got);
        self.art.put(&object, a.clone());
        Ok(a)
    }

    /// Only what this device holds (the first paint never waits).
    pub fn art_local(&self, n: &str) -> Option<Arc<Vec<u8>>> {
        let object = Library::art(n)?.as_str().to_string();
        if let Some(a) = self.art.get(&object) { return Some(a); }
        let a = Arc::new(self.disk.get(&object)?);
        self.art.put(&object, a.clone());
        Some(a)
    }

    /// Covers the screens draw that this device does not hold yet.
    pub fn art_missing(&self) -> Vec<String> {
        let mut want: Vec<String> = self.tracks().filter_map(|t| t.art.clone()).collect();
        want.sort();
        want.dedup();
        want.retain(|n| Library::art(n).is_some_and(|o| !self.disk.has(o.as_str())));
        want
    }

    /// Add one file, as Import settled it: `read` is what the tag reader
    /// found, `edited` what the person changed. The original is streamed
    /// in (read once to fingerprint it, then, unless the library holds the
    /// same bytes, stored behind the kept header, never held whole); the
    /// small copy, when the caller made one (core/music/play encodes),
    /// beside it; the cover and lyrics; the entry last, after its bytes.
    pub fn add_file(&mut self, b: &dyn Blobs, open: &dyn Fn() -> std::io::Result<Box<dyn Read>>, read: &tags::Read, edited: Tags,
        small: Option<&dyn Fn() -> std::io::Result<Box<dyn Read>>>, now: i64) -> Result<String, String> {
        let adder = self.adder(b)?;
        let added = adder.store(b, open, read, edited, small, now, &|fp| self.holds(fp))?;
        self.added(added)
    }

    /// What an add needs of the library, so that its bytes are stored with
    /// the library free for the screens (an import takes minutes).
    pub fn adder(&self, b: &dyn Blobs) -> Result<Adder, String> {
        self.writable(b)?;
        self.may(Action::Add)?;
        Ok(Adder { fp_key: self.fp_key, disk: self.disk.clone(), me: self.me.clone(), position: self.position, small_copies: self.library_settings().small_copies, fresh: Self::fresh(b).is_ok(), loud: None })
    }

    /// The stored original with this fingerprint, if a track that is not in Trash names it: one
    /// that is may be freed, by a device that does not know of the add yet.
    pub fn holds(&self, fp: &str) -> Option<String> {
        self.local.prints.get(fp).filter(|c| !self.local.lost.contains(*c)).filter(|c| self.local.tracks.values().any(|t| !t.entry.freed && t.entry.trashed.is_none() && t.entry.track.original == **c)).cloned()
    }

    /// A stored add taken into this device's view of the library.
    pub fn added(&mut self, a: Added) -> Result<String, String> {
        let id = a.entry.track.id.clone();
        if let Some(l) = a.lyrics {
            let h = self.held(l);
            self.local.lyrics.insert(id.clone(), h);
        }
        self.local.prints.insert(a.fp, a.entry.track.original.clone());
        self.local.tracks.insert(id.clone(), Taken { entry: a.entry, ingested: self.position });
        self.save()?;
        Ok(id)
    }

    // the small copy of an original, behind the kept header, once
    fn put_small_object(b: &dyn Blobs, content: &str, small: &dyn Fn() -> std::io::Result<Box<dyn Read>>) -> Result<(), String> {
        let object = name(Library::small(content))?;
        if b.get_range(&object, 0, kept::HEAD as u64).is_ok_and(|h| kept::head(&h).is_ok()) { return Ok(()); }
        let (mut hash, mut len) = (blake3::Hasher::new(), 0u64);
        let mut r = small().map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = r.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 { break; }
            hash.update(&buf[..n]);
            len += n as u64;
        }
        let head = kept::stored_head(len, hash.finalize().as_bytes());
        let mut body = std::io::Read::chain(std::io::Cursor::new(head), std::io::Read::take(small().map_err(|e| e.to_string())?, len));
        b.put_reader(&object, &mut body)
    }

    /// A small copy made later for a track without one (a change of the
    /// entry: the edit right).
    pub fn set_small(&mut self, b: &dyn Blobs, track: &str, small: &dyn Fn() -> std::io::Result<Box<dyn Read>>) -> Result<(), String> {
        self.writable(b)?;
        self.may(Action::Edit)?;
        let mut t = self.entry(track).cloned().ok_or("no such track")?;
        Self::put_small_object(b, &t.track.original, small)?;
        t.track.small = Some(t.track.original.clone());
        self.write_entry(b, t.track, t.trashed)
    }

    /// Tags (and cover, lyrics flag) changed by someone with the edit right:
    /// the entry written alone.
    pub fn edit(&mut self, b: &dyn Blobs, track: &str, f: impl FnOnce(&mut Track)) -> Result<(), String> {
        self.writable(b)?;
        self.may(Action::Edit)?;
        let e = self.entry(track).cloned().ok_or("no such track")?;
        let mut t = e.track.clone();
        f(&mut t);
        (t.id, t.original, t.size) = (e.track.id, e.track.original, e.track.size);
        self.write_entry(b, t, e.trashed)
    }

    /// Lyrics kept with a track (looked up by someone with the edit right).
    pub fn set_lyrics(&mut self, b: &dyn Blobs, track: &str, l: StoredLyrics) -> Result<(), String> {
        self.writable(b)?;
        self.may(Action::Edit)?;
        if l.plain.as_ref().map_or(0, String::len) > tags::MAX_LYRICS { return Err("lyrics too long".into()); }
        let e = self.entry(track).cloned().ok_or("no such track")?;
        let l = self.signed(l);
        Self::put_json(b, &name(Library::lyrics(track))?, &l)?;
        let h = self.held(l);
        self.local.lyrics.insert(track.into(), h);
        if !e.track.lyrics {
            let mut t = e.track;
            t.lyrics = true;
            return self.write_entry(b, t, e.trashed);
        }
        self.save()
    }

    /// What MusicBrainz said of a release or artist, kept in the library.
    pub fn set_details(&mut self, b: &dyn Blobs, mbid: &str, d: serde_json::Value) -> Result<(), String> {
        self.writable(b)?;
        self.may(Action::Edit)?;
        let d = self.signed(d);
        Self::put_json(b, &name(Library::looked_up(mbid))?, &d)?;
        let h = self.held(d);
        self.local.details.insert(mbid.into(), h);
        self.save()
    }

    /// The library's settings: owners and admins only.
    pub fn set_library_settings(&mut self, b: &dyn Blobs, s: LibrarySettings) -> Result<(), String> {
        self.writable(b)?;
        let manager = match &self.lib {
            access::Library::Personal(o) => *o == self.me,
            access::Library::Shared(_) => matches!(self.standing.role, Some(rights::Role::Owner | rights::Role::Admin)) && self.standing.rung >= Some(Rung::Write),
        };
        if !manager { return Err("only owners and admins change the library's settings".into()); }
        let s = self.signed(s);
        Self::put_json(b, Library::settings().as_str(), &s)?;
        let h = self.held(s);
        self.local.settings = Some(h);
        self.save()
    }

    /// Removing: into Trash (the delete right), until it is put back or a person empties Trash.
    pub fn remove(&mut self, b: &dyn Blobs, track: &str, now: i64) -> Result<(), String> {
        self.writable(b)?;
        self.may(Action::Trash)?;
        let e = self.entry(track).cloned().ok_or("no such track")?;
        if e.trashed.is_some() { return Ok(()); }
        self.write_entry(b, e.track, Some(now))
    }

    pub fn restore(&mut self, b: &dyn Blobs, track: &str) -> Result<(), String> {
        self.writable(b)?;
        self.may(Action::Restore)?;
        let e = self.entry(track).cloned().ok_or("no such track")?;
        if e.trashed.is_none() { return Ok(()); }
        self.write_entry(b, e.track, None)
    }

    /// The freeing pass, as Photos' is (a mark, a week, a read again): tracks
    /// whose time in Trash is up are first MARKED in storage
    /// (`music/gone/<id>`, the day and the Trash time it was marked for), and
    /// freed only when the mark is a week old by its own date and by when
    /// this device first saw it, and a read of storage then still has the
    /// track in the same Trash. A track brought back (or edited, or put back
    /// in Trash later) by any device in between loses its mark and stays.
    /// Freed: lyrics gone, the entry's last version a signed tombstone
    /// (`freed`) so no device reads a missing object as a removal, and an
    /// original and its small copy only when, read again, no entry refers to
    /// them. Anything unsure is kept: a mark from the future (a clock that
    /// disagrees) frees nothing at all. Owner only in a shared library.
    pub fn purge(&mut self, b: &dyn Blobs, mine: &Mine, now: i64, standing: &dyn Fn(&str, u64) -> Standing) -> Result<usize, String> {
        self.free_due(b, mine, now, standing, true)
    }

    /// A person emptied Trash of these tracks. They leave Trash at once, on
    /// every device that reads the mark; nothing is destroyed yet, so nothing
    /// is waited for and it works offline. `finish_emptied` frees them. One
    /// no longer in Trash is left alone. How many were emptied.
    pub fn empty_trash(&mut self, b: &dyn Blobs, ids: &[String], now: i64) -> Result<usize, String> {
        self.writable(b)?;
        if !self.may_free() { return Err("only an owner empties Trash".into()); }
        let these: Vec<(String, i64)> = self.trash().into_iter().filter(|(t, _)| ids.contains(&t.id)).map(|(t, at)| (t.id.clone(), at)).collect();
        for (id, trashed) in &these {
            Self::put_json_text(b, &name(Library::gone(id))?, &format!("{now} {trashed} {EMPTIED}"))?;
            self.local.emptied.insert(id.clone(), *trashed);
            self.local.seen_marks.insert(id.clone(), now);
        }
        self.save()?;
        Ok(these.len())
    }

    /// A change of a shared library this device kept until its space could be reached (`name` and
    /// `text` as they were put), taken into this view: joined with what others changed meanwhile.
    /// Where it stands already nothing changes. False: the song is freed, so there is nothing to change.
    pub fn take_late(&mut self, name: &str, text: &str) -> Result<bool, String> {
        match names::parse_copy(name) {
            Some((Kind::Track, id, false)) => {
                let e: Entry = serde_json::from_str(text).map_err(|e| e.to_string())?;
                if e.track.id != id { return Err("another song's change".into()); }
                let joined = match self.local.tracks.get(id).map(|t| &t.entry) {
                    Some(now) if now.freed => return Ok(false),
                    Some(now) => merge_entries(now, &e),
                    None => e,
                };
                if self.local.tracks.get(id).is_some_and(|t| t.entry == joined) { return Ok(true); }
                self.local.tracks.insert(id.into(), Taken { entry: joined, ingested: self.position });
            }
            // those that came with a song that waits
            Some((Kind::Lyrics, id, false)) => {
                if self.local.lyrics.contains_key(id) || self.track(id).is_none() { return Ok(true); }
                let l = self.held(serde_json::from_str(text).map_err(|e| e.to_string())?);
                self.local.lyrics.insert(id.into(), l);
            }
            Some((Kind::Gone, id, false)) => {
                let (at, trashed, _) = mark_of(text.as_bytes()).ok_or("not a mark")?;
                // put back by somebody since: it stays
                if self.local.tracks.get(id).is_none_or(|t| t.entry.freed || t.entry.trashed != Some(trashed)) { return Ok(false); }
                self.local.emptied.insert(id.into(), trashed);
                self.local.seen_marks.entry(id.into()).or_insert(at);
            }
            _ => return Err("not a change that is kept".into()),
        }
        self.save().map(|()| true)
    }

    /// The same change written to its space now, as it stands here after `take_late`.
    pub fn send_late(&mut self, b: &dyn Blobs, name: &str, text: &str) -> Result<(), String> {
        Self::fresh(b)?;
        match names::parse_copy(name) {
            Some((Kind::Track, id, false)) => {
                self.may(Action::Edit)?;
                let held = self.local.tracks.get_mut(id).ok_or("no such track")?;
                (held.entry.writer, held.entry.position, held.ingested) = (self.me.clone(), self.position, self.position);
                Self::put_json(b, name, &held.entry)?;
                self.save()
            }
            Some((Kind::Lyrics, id, false)) => {
                self.may(Action::Edit)?;
                let mut held = self.local.lyrics.get(id).cloned().ok_or("no such lyrics")?;
                (held.signed.writer, held.signed.position, held.ingested) = (self.me.clone(), self.position, self.position);
                Self::put_json(b, name, &held.signed)?;
                self.local.lyrics.insert(id.into(), held);
                self.save()
            }
            Some((Kind::Gone, ..)) if !self.may_free() => Err("only an owner empties Trash".into()),
            Some((Kind::Gone, ..)) => Self::put_json_text(b, name, text),
            _ => Err("not a change that is kept".into()),
        }
    }

    /// A change that was refused, taken out of this view: `was`, the song as it stood before
    /// (`Before::of`), is there again, and the next refresh reads it anew.
    pub fn undo_late(&mut self, name: &str, was: Option<&str>) -> Result<(), String> {
        match names::parse_copy(name) {
            Some((Kind::Track, id, false)) => {
                match was.and_then(|w| serde_json::from_str::<Entry>(w).ok()) {
                    Some(entry) => { self.local.tracks.insert(id.into(), Taken { entry, ingested: self.position }); }
                    None => { self.local.tracks.remove(id); }
                }
            }
            Some((Kind::Lyrics, id, false)) => { self.local.lyrics.remove(id); }
            Some((Kind::Gone, id, false)) => { self.local.emptied.remove(id); self.local.seen_marks.remove(id); }
            _ => return Err("not a change that is kept".into()),
        }
        self.local.stamps.remove(name);
        self.save()
    }

    /// Frees what a person emptied `EMPTIED_HOLD` ago or more, by the same rules as
    /// `purge`, and nothing else: what only lies in Trash stays. Asks
    /// storage nothing while there is nothing to free.
    pub fn finish_emptied(&mut self, b: &dyn Blobs, mine: &Mine, now: i64, standing: &dyn Fn(&str, u64) -> Standing) -> Result<usize, String> {
        let held = |id: &str| self.local.seen_marks.get(id).is_some_and(|at| now.saturating_sub(*at) >= EMPTIED_HOLD);
        if !self.local.tracks.values().any(|t| !t.entry.freed && self.is_emptied(&t.entry) && held(&t.entry.track.id)) { return Ok(0); }
        self.free_due(b, mine, now, standing, false)
    }

    // `aged`: what has been in Trash for its days too, not only what a person emptied
    fn free_due(&mut self, b: &dyn Blobs, mine: &Mine, now: i64, standing: &dyn Fn(&str, u64) -> Standing, aged: bool) -> Result<usize, String> {
        Self::fresh(b)?;
        if !self.may_free() { return Err("only an owner empties Trash".into()); }
        // nothing is destroyed on a stale view of the access record
        let stale_view = |m: &Music| matches!(m.lib, access::Library::Shared(_)) && now.saturating_sub(m.record_seen) > RECORD_LAG;
        if stale_view(self) { return Err("Music is catching up with the organisation's record; try again in a moment".into()); }
        // read again first: what is decided is decided on storage as it is now, not as this device last saw it
        self.refresh(b, mine, standing, now)?;
        if self.stale || stale_view(self) { return Err("Music is catching up with the organisation's record; try again in a moment".into()); }
        self.all_read()?;
        let days = i64::from(TRASH_DAYS) * 86_400;
        let due: BTreeMap<String, Entry> = self.local.tracks.iter()
            .filter(|(_, t)| !t.entry.freed && ((aged && t.entry.trashed.is_some_and(|at| at + days <= now)) || self.is_emptied(&t.entry)))
            .map(|(id, t)| (id.clone(), t.entry.clone())).collect();
        // the marks in storage (`mark_of`); one that no person made is `purge`'s alone
        let mut marks: BTreeMap<String, (i64, i64, i64)> = BTreeMap::new();
        for (n, _) in b.list("music/gone/")? {
            let Some((names::Kind::Gone, id, false)) = names::parse_copy(&n) else { continue };
            match b.get(&n).ok().and_then(|x| mark_of(&x)) {
                Some((when, trashed, by_person)) => { if aged || by_person { marks.insert(id.to_string(), (when, trashed, if by_person { EMPTIED_HOLD } else { GRACE })); } }
                None => b.delete(&n)?,
            }
        }
        let doubt = marks.values().any(|(when, ..)| *when > now.saturating_add(CLOCK_DOUBT));
        if aged { self.local.seen_marks.retain(|id, _| marks.contains_key(id)); }
        // emptied, yet its mark is not in storage: it is in Trash again, for the person to say
        self.local.emptied.retain(|id, _| marks.contains_key(id));
        let mut ready: Vec<Entry> = Vec::new();
        // a mark whose track is not due (brought back, or in Trash again since) goes; each due track has one
        for (id, (when, trashed, hold)) in marks.clone() {
            let still = due.get(&id).is_some_and(|e| e.trashed == Some(trashed));
            if !still {
                b.delete(&name(Library::gone(&id))?)?;
                self.local.seen_marks.remove(&id);
                marks.remove(&id);
                continue;
            }
            let first = *self.local.seen_marks.entry(id.clone()).or_insert(now);
            if !doubt && now.saturating_sub(when) >= hold && now.saturating_sub(first) >= hold { if let Some(e) = due.get(&id) { ready.push(e.clone()); } }
        }
        for (id, e) in &due {
            if marks.contains_key(id) || !aged { continue; }
            let trashed = e.trashed.unwrap_or(0);
            Self::put_json_text(b, &name(Library::gone(id))?, &format!("{now} {trashed}"))?;
            self.local.seen_marks.insert(id.clone(), now);
        }
        self.save()?;
        for e in &ready {
            if e.track.lyrics { b.delete(&name(Library::lyrics(&e.track.id))?)?; }
            let tomb = Entry { writer: self.me.clone(), position: self.position, freed: true, ..e.clone() };
            Self::put_json(b, &name(Library::track(&e.track.id))?, &tomb)?;
            self.local.freed_files.insert(e.track.original.clone());
            self.local.tracks.insert(e.track.id.clone(), Taken { entry: tomb, ingested: self.position });
            self.local.lyrics.remove(&e.track.id);
            b.delete(&name(Library::gone(&e.track.id))?)?;
            self.local.seen_marks.remove(&e.track.id);
        }
        self.save()?;
        self.refresh(b, mine, standing, now)?;
        // bytes go only after an up-to-date read of every entry
        if self.stale || stale_view(self) { return Err("Music is catching up with the organisation's record; try again in a moment".into()); }
        self.all_read()?;
        let gone: Vec<Track> = ready.into_iter().map(|e| e.track).collect();
        for t in &gone {
            if self.refers(&t.original) { continue; }
            let small = name(Library::small(&t.original))?;
            if t.small.is_some() || b.get_range(&small, 0, 1).is_ok() { b.delete(&small)?; }
            b.delete(&name(Library::original(&t.original))?)?;
            self.local.prints.retain(|_, c| *c != t.original);
        }
        self.save()?;
        Ok(gone.len())
    }

    // an entry that cannot be read may name any file: like one that cannot be fetched
    fn all_read(&self) -> Result<(), String> {
        match self.local.unread.first() { None => Ok(()), Some(n) => Err(format!("{n} cannot be read")) }
    }

    /// The files freed while a song still named them, a device that was away having put it back or
    /// added it again, that this device holds whole. Each is stored again (`LostFile::store`, with the
    /// library free for the screens) and then shown again (`found`).
    pub fn lost_files(&self) -> Vec<LostFile> {
        if self.local.lost.is_empty() || self.may(Action::Edit).is_err() { return Vec::new(); }
        let whole = |object: Result<String, String>| object.ok().and_then(|o| self.whole(o));
        self.local.lost.iter().filter_map(|c| Some(LostFile { content: c.clone(), original: whole(name(Library::original(c)))?, small: whole(name(Library::small(c))) })).collect()
    }

    /// A lost file is in storage again: its songs are there again, and said once more, since the
    /// freeing wrote over them.
    pub fn found(&mut self, b: &dyn Blobs, f: &LostFile) -> Result<(), String> {
        let songs: Vec<Entry> = self.local.tracks.values().map(|t| &t.entry).filter(|e| !e.freed && e.track.original == f.content).cloned().collect();
        for e in songs { self.write_entry(b, e.track, e.trashed)?; }
        self.local.lost.remove(&f.content);
        self.save()
    }

    /// A track's stored object for `q` (the original when it has no small
    /// copy) and the audio's length.
    pub fn stored(&self, b: &dyn Blobs, track: &str, q: Quality) -> Result<(String, u64), String> {
        let t = self.track(track).ok_or("no such track")?;
        match (q, &t.small) {
            (Quality::Small, Some(c)) => {
                let object = name(Library::small(c))?;
                if let Some(n) = self.small_sizes.lock().unwrap_or_else(|e| e.into_inner()).get(&object) { return Ok((object, *n)); }
                // its length from its kept header, in its first whole block
                let first = match self.block(b, &object, 0) {
                    // freed once and stored again by a device that held the original alone
                    Err(_) if self.local.freed_files.contains(&t.original) => return Ok((name(Library::original(&t.original))?, t.size)),
                    first => first?,
                };
                let (_, n) = kept::head(&first)?;
                self.small_sizes.lock().unwrap_or_else(|e| e.into_inner()).insert(object.clone(), n);
                Ok((object, n))
            }
            _ => Ok((name(Library::original(&t.original))?, t.size)),
        }
    }

    // Whole block `i` of a stored object: a part or opening this device
    // holds, a block read lately, else storage, read whole
    fn block(&self, b: &dyn Blobs, object: &str, i: u64) -> Result<Arc<Vec<u8>>, String> {
        let key = block_name(object, i);
        if let Some(hit) = self.blocks.get(&key) { return Ok(hit); }
        let p = i * READ / PART;
        if self.local.downloads.contains_key(object) || self.local.cached.contains_key(object) {
            if let Some(part) = self.parts(object).get(&part_name(object, p)) {
                let s = (i * READ - p * PART) as usize;
                if s < part.len() {
                    let got = Arc::new(part[s..(s + READ as usize).min(part.len())].to_vec());
                    self.blocks.put(&key, got.clone());
                    return Ok(got);
                }
            }
        }
        if i == 0 {
            if let Some(h) = self.parts(object).get(&opening_name(object)) {
                let got = Arc::new(h);
                self.blocks.put(&key, got.clone());
                return Ok(got);
            }
        }
        let got = Arc::new(b.get_range(object, i * READ, READ)?);
        self.blocks.put(&key, got.clone());
        Ok(got)
    }

    /// Part of a track's audio, at most `MOST_READ` from `start`, and its
    /// whole length: assembled from whole blocks, decrypted in memory;
    /// nothing plaintext is written to disk.
    pub fn track_range(&self, b: &dyn Blobs, track: &str, q: Quality, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
        let (object, total) = self.stored(b, track, q)?;
        if start >= total { return Err("past the track's end".into()); }
        let len = len.min(MOST_READ).min(total - start);
        let (from, to) = (kept::HEAD as u64 + start, kept::HEAD as u64 + start + len);
        let mut out = Vec::with_capacity(len as usize);
        for i in from / READ..to.div_ceil(READ) {
            let blk = self.block(b, &object, i)?;
            let (s, e) = (from.max(i * READ) - i * READ, to.min((i + 1) * READ) - i * READ);
            if e as usize > blk.len() { return Err("a block cut short".into()); }
            out.extend_from_slice(&blk[s as usize..e as usize]);
        }
        Ok((out, total))
    }

    /// The opening block of a track likely next, kept sealed on this
    /// device under the cache key, so a play starts with no network.
    pub fn warm(&self, b: &dyn Blobs, track: &str, q: Quality) -> Result<(), String> {
        let (object, _) = self.stored(b, track, q)?;
        if self.parts(&object).has(&opening_name(&object)) { return Ok(()); }
        let first = self.block(b, &object, 0)?;
        self.parts(&object).put(&opening_name(&object), &first)
    }

    fn object_size(&self, b: &dyn Blobs, track: &str, q: Quality) -> Result<(String, u64), String> {
        let (object, len) = self.stored(b, track, q)?;
        Ok((object, kept::HEAD as u64 + len))
    }

    pub fn downloads(&self) -> &BTreeMap<String, Download> { &self.local.downloads }
    /// Bytes the downloads take.
    pub fn downloaded_bytes(&self) -> u64 { self.local.downloads.values().map(|d| d.size).sum() }

    /// Begin keeping a track of an album or playlist (`group`) here, its
    /// parts fetched with `download_part`; refused past `cap`. The object
    /// it keeps, to fetch.
    pub fn download_start(&mut self, b: &dyn Blobs, track: &str, q: Quality, group: &str, now: i64, cap: u64) -> Result<String, String> {
        let (object, size) = self.object_size(b, track, q)?;
        if !self.local.downloads.contains_key(&object) && self.downloaded_bytes() + size > cap { return Err("past the downloads' size cap".into()); }
        // a cached copy becomes a download: it no longer counts in the cache
        self.local.cached.remove(&object);
        let d = self.local.downloads.entry(object.clone()).or_insert(Download { object: object.clone(), size, done: false, at: now, groups: BTreeSet::new() });
        d.groups.insert(group.into());
        self.save()?;
        Ok(object)
    }

    /// Part `i` of a kept object, from storage into this device's cache (a
    /// part here already is not read again). Whether it was the last.
    pub fn download_part(&self, b: &dyn Blobs, object: &str, i: u64) -> Result<bool, String> {
        let size = self.local.downloads.get(object).map(|d| d.size).or_else(|| self.local.cached.get(object).map(|c| c.size)).ok_or("not kept")?;
        let parts = size.div_ceil(PART);
        if i >= parts { return Ok(true); }
        let n = part_name(object, i);
        if !self.parts(object).has(&n) {
            let want = PART.min(size - i * PART);
            let mut bytes = Vec::with_capacity(want as usize);
            for blk in (i * PART / READ)..((i * PART + want).div_ceil(READ)) {
                bytes.extend_from_slice(&b.get_range(object, blk * READ, READ)?);
            }
            if bytes.len() as u64 != want { return Err("a part cut short".into()); }
            self.parts(object).put(&n, &bytes)?;
        }
        Ok(i + 1 == parts)
    }

    pub fn download_done(&mut self, object: &str) -> Result<(), String> {
        if let Some(d) = self.local.downloads.get_mut(object) { d.done = true; }
        self.save()
    }

    /// An album or playlist no longer downloaded: what no other kept goes.
    pub fn download_remove(&mut self, group: &str) -> Result<(), String> {
        let mut gone = Vec::new();
        for (o, d) in self.local.downloads.iter_mut() {
            d.groups.remove(group);
            if d.groups.is_empty() { gone.push((o.clone(), d.size)); }
        }
        for (o, size) in gone {
            self.local.downloads.remove(&o);
            self.drop_parts(&o, size);
        }
        self.save()
    }

    fn drop_parts(&self, object: &str, size: u64) {
        if self.local.downloads.contains_key(object) || self.local.cached.contains_key(object) { return; }
        let parts = self.parts(object);
        for i in 0..size.div_ceil(PART) { parts.remove(&part_name(object, i)); }
        parts.remove(&opening_name(object));
        for i in 0..size.div_ceil(READ) { self.blocks.forget(&block_name(object, i)); }
    }

    pub fn cached(&self) -> &BTreeMap<String, Cached> { &self.local.cached }
    /// Bytes the smart cache takes (downloads not counted).
    pub fn cached_bytes(&self) -> u64 { self.local.cached.values().map(|c| c.size).sum() }

    /// Keep a track in the smart cache, within `cap`: room is made from the
    /// least recently played first, never from a download. A Jamendo track
    /// is kept only while in the queue, and not at all outside it. Whether
    /// it is kept; its parts come with `download_part`.
    pub fn cache_start(&mut self, b: &dyn Blobs, track: &str, q: Quality, now: i64, cap: u64, ask: CacheAsk) -> Result<Option<String>, String> {
        if ask.jamendo && !ask.in_queue { return Ok(None); }
        let (object, size) = self.object_size(b, track, q)?;
        if self.local.downloads.contains_key(&object) { return Ok(Some(object)); }
        if let Some(c) = self.local.cached.get_mut(&object) {
            c.tracks.insert(track.into());
            c.queue_only &= ask.jamendo;
            self.save()?;
            return Ok(Some(object));
        }
        if size > cap { return Ok(None); }
        self.cache_room(cap - size)?;
        self.local.cached.insert(object.clone(), Cached { size, played: now, tracks: [track.to_string()].into(), queue_only: ask.jamendo });
        self.save()?;
        Ok(Some(object))
    }

    /// Down to `cap`: the least recently played go first (ties by name).
    pub fn cache_room(&mut self, cap: u64) -> Result<(), String> {
        let mut order: Vec<(i64, String)> = self.local.cached.iter().map(|(o, c)| (c.played, o.clone())).collect();
        order.sort();
        for (_, o) in order {
            if self.cached_bytes() <= cap { break; }
            if let Some(c) = self.local.cached.remove(&o) { self.drop_parts(&o, c.size); }
        }
        self.save()
    }

    /// A track played now: its cached copies are the last to go.
    pub fn cache_played(&mut self, track: &str, now: i64) -> Result<(), String> {
        for c in self.local.cached.values_mut().filter(|c| c.tracks.contains(track)) { c.played = c.played.max(now); }
        self.save()
    }

    /// The queue changed: what was kept only for it and is out of it goes.
    pub fn cache_queue(&mut self, queue: &[TrackRef]) -> Result<(), String> {
        let ids: BTreeSet<&str> = queue.iter().filter(|r| r.space == self.space).map(|r| r.id.as_str()).collect();
        let gone: Vec<(String, u64)> = self.local.cached.iter().filter(|(_, c)| c.queue_only && !c.tracks.iter().any(|t| ids.contains(t.as_str()))).map(|(o, c)| (o.clone(), c.size)).collect();
        for (o, size) in gone {
            self.local.cached.remove(&o);
            self.drop_parts(&o, size);
        }
        self.save()
    }

    /// The device locked out or removed (T15): every download, cached part
    /// and opening goes, and the cache key with them, so a copy of a part
    /// taken before never opens again.
    pub fn drop_cache(&mut self) -> Result<(), String> {
        // no folder is nothing to remove; one that cannot be read is said, and nothing else is dropped
        match std::fs::read_dir(&self.parts_dir) {
            Ok(rd) => for e in rd {
                let path = e.map_err(|e| e.to_string())?.path();
                std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("the cache's parts cannot be listed: {e}")),
        }
        let fresh = commonty_storage::crypto::random_bytes::<32>().map_err(|e| e.to_string())?;
        self.cache_key = fresh;
        self.blocks = Memory::new(64 << 20);
        self.local.downloads.clear();
        self.local.cached.clear();
        self.save()
    }

    pub fn playlists(&self) -> impl Iterator<Item = &Playlist> { self.local.own.playlists.values().filter(|p| !p.deleted) }
    /// One of the person's playlists, a removed one too.
    pub fn playlist(&self, id: &str) -> Option<&Playlist> { self.local.own.playlists.get(id) }
    pub fn marks(&self, space: &str) -> Option<&Marks> { self.local.own.marks.get(space) }
    pub fn queue(&self) -> Option<&Queue> { self.local.own.queue.as_ref() }
    pub fn subscriptions(&self) -> &Subscriptions { &self.local.own.subscriptions }

    // a change to the person's podcasts, merged with what this device holds and what
    // storage holds, written, and kept
    fn say_subscriptions(&mut self, mine: &Mine, change: Subscriptions) -> Result<(), String> {
        if !change.valid() { return Err("not a podcast".into()); }
        let n = Personal::podcasts();
        let here = self.local.own.subscriptions.clone();
        let merged = Self::write_own(mine, n.as_str(), &|there: Option<Subscriptions>| here.merge(&there.unwrap_or_default()).merge(&change)).map_err(|e| if e.contains("not a record") { "too many podcasts".to_string() } else { e })?;
        self.local.own.subscriptions = merged;
        self.save()
    }

    pub fn servers(&self) -> &Servers { &self.local.own.servers }

    fn say_servers(&mut self, mine: &Mine, change: Servers) -> Result<(), String> {
        if !change.valid() { return Err("not a server".into()); }
        let n = Personal::servers();
        let here = self.local.own.servers.clone();
        let merged = Self::write_own(mine, n.as_str(), &|there: Option<Servers>| here.merge(&there.unwrap_or_default()).merge(&change)).map_err(|e| if e.contains("not a record") { "too many servers".to_string() } else { e })?;
        self.local.own.servers = merged;
        self.save()
    }

    /// A server added (or changed): the id is random, the later word stands.
    pub fn add_server(&mut self, mine: &Mine, id: &str, mut source: Source) -> Result<(), String> {
        source.added = self.local.own.servers.items.get(id).map_or(source.at, |s| s.added);
        let mut c = Servers::default();
        c.items.insert(id.into(), source);
        self.say_servers(mine, c)
    }

    /// A server no longer used: kept as removed, its password dropped, so no device brings it back.
    pub fn remove_server(&mut self, mine: &Mine, id: &str, now: i64) -> Result<(), String> {
        let mut s = self.local.own.servers.items.get(id).cloned().ok_or("not a server of yours")?;
        (s.removed, s.at, s.password) = (true, after(now, Some(s.at)), String::new());
        let mut c = Servers::default();
        c.items.insert(id.into(), s);
        self.say_servers(mine, c)
    }

    /// A podcast followed (again, after a removal: the newer word stands).
    pub fn subscribe(&mut self, mine: &Mine, url: &str, title: &str, now: i64) -> Result<(), String> {
        let mut c = Subscriptions::default();
        let was = self.local.own.subscriptions.feeds.get(url);
        c.feeds.insert(url.into(), Sub { title: title.into(), added: was.map_or(now, |s| s.added), at: after(now, was.map(|s| s.at)), removed: false, played: Default::default() });
        self.say_subscriptions(mine, c)
    }

    /// A podcast no longer followed: kept as removed so no device brings it back.
    pub fn unsubscribe(&mut self, mine: &Mine, url: &str, now: i64) -> Result<(), String> {
        let mut s = self.local.own.subscriptions.feeds.get(url).cloned().ok_or("not a podcast of yours")?;
        (s.removed, s.at) = (true, after(now, Some(s.at)));
        let mut c = Subscriptions::default();
        c.feeds.insert(url.into(), s);
        self.say_subscriptions(mine, c)
    }

    /// How far the person got in an episode of a podcast they follow.
    pub fn listened(&mut self, mine: &Mine, url: &str, episode: &str, ms: u64, done: bool, now: i64) -> Result<(), String> {
        let mut s = self.local.own.subscriptions.feeds.get(url).filter(|s| !s.removed).cloned().ok_or("not a podcast of yours")?;
        // a place is a word on the episode alone: the subscription's own word (title, removal) keeps its date
        let at = after(now, s.played.get(episode).map(|p| p.at));
        s.played = [(episode.to_string(), Played { ms, done, at })].into();
        let mut c = Subscriptions::default();
        c.feeds.insert(url.into(), s);
        self.say_subscriptions(mine, c)
    }
    pub fn settings(&self) -> &Settings { &self.local.own.settings }
    /// Every line of the person's history this device knows, oldest first.
    pub fn history(&self) -> Vec<Play> {
        let from = self.local.own.settings.history_from;
        let mut all = self.local.own.history.values().fold(Vec::new(), |acc, v| history::merge(&acc, v));
        all.retain(|p| p.at >= from);
        all
    }

    /// Whether anything is in it.
    pub fn listened_any(&self) -> bool {
        self.local.own.history.values().flatten().any(|p| p.at >= self.local.own.settings.history_from)
    }

    /// A new, empty playlist (stored with `save_playlist`).
    pub fn new_playlist(name: &str, now: i64) -> Result<Playlist, String> {
        Ok(Playlist { id: random_id()?, name: name.into(), picture: None, tracks: Vec::new(), changed: now, deleted: false })
    }

    /// A playlist into the person's own storage, merged with what another
    /// device stored there (the later wins).
    pub fn save_playlist(&mut self, mine: &Mine, p: Playlist) -> Result<(), String> {
        if !p.valid() { return Err("not a playlist".into()); }
        let n = Personal::playlist(&p.id).ok_or("not a playlist")?;
        let merged = Self::write_own(mine, n.as_str(), &|there: Option<Playlist>| match there { Some(there) => p.merge(&there), None => p.clone() })?;
        let here = match self.local.own.playlists.get(&merged.id) { Some(h) => h.merge(&merged), None => merged };
        self.local.own.playlists.insert(here.id.clone(), here);
        self.save()
    }

    pub fn saved(&self) -> &Saved { &self.local.own.saved }

    /// A catalogue's record saved, or (with `removed`) no longer.
    pub fn save_record(&mut self, mine: &Mine, mut r: Record) -> Result<(), String> {
        let key = format!("{}/{}", r.source, r.id);
        if let Some(was) = self.local.own.saved.items.get(&key) { r.at = r.at.max(was.at + 1); }
        let mut c = Saved::default();
        c.items.insert(key, r);
        if !c.valid() { return Err("not a record".into()); }
        let here = self.local.own.saved.clone();
        let merged = Self::write_own(mine, Personal::saved().as_str(), &|there: Option<Saved>| here.merge(&there.unwrap_or_default()).merge(&c)).map_err(|e| if e.contains("not a record") { "too many saved records".to_string() } else { e })?;
        self.local.own.saved = merged;
        self.save()
    }

    /// The catalogues' songs that are in playlists.
    pub fn free(&self) -> &Free { &self.local.own.free }

    /// What catalogues' songs are, kept before a playlist names them. Ones that are here already
    /// are not written again.
    pub fn keep_free(&mut self, mine: &Mine, songs: Vec<FreeSong>) -> Result<(), String> {
        let mut c = Free::default();
        for s in songs {
            let id = FreeSong::id(&s.source, &s.record, &s.song);
            if !self.local.own.free.items.contains_key(&id) { c.items.insert(id, s); }
        }
        if c.items.is_empty() { return Ok(()); }
        if !c.valid() { return Err("not a song".into()); }
        let here = self.local.own.free.clone();
        let merged = Self::write_own(mine, Personal::free().as_str(), &|there: Option<Free>| here.merge(&there.unwrap_or_default()).merge(&c)).map_err(|e| if e.contains("not a record") { "too many songs in playlists".to_string() } else { e })?;
        self.local.own.free = merged;
        self.save()
    }

    pub fn folders(&self) -> &Folders { &self.local.own.folders }

    fn say_folders(&mut self, mine: &Mine, change: Folders) -> Result<(), String> {
        if !change.valid() { return Err("not a folder".into()); }
        let here = self.local.own.folders.clone();
        let merged = Self::write_own(mine, Personal::folders().as_str(), &|there: Option<Folders>| here.merge(&there.unwrap_or_default()).merge(&change)).map_err(|e| if e.contains("not a record") { "too many folders".to_string() } else { e })?;
        self.local.own.folders = merged;
        self.save()
    }

    /// A new folder for playlists; its id.
    pub fn add_folder(&mut self, mine: &Mine, name: &str, now: i64) -> Result<String, String> {
        let id = random_id()?;
        self.name_folder(mine, &id, name, false, now)?;
        Ok(id)
    }

    /// A folder's name, or that it is gone: its playlists stay, in none.
    pub fn name_folder(&mut self, mine: &Mine, id: &str, name: &str, removed: bool, now: i64) -> Result<(), String> {
        let mut c = Folders::default();
        c.items.insert(id.into(), Folder { name: name.into(), at: self.local.own.folders.items.get(id).map_or(now, |f| now.max(f.at + 1)), removed });
        self.say_folders(mine, c)
    }

    /// A playlist into a folder, or out of the one it is in.
    pub fn place_playlist(&mut self, mine: &Mine, playlist: &str, folder: Option<&str>, now: i64) -> Result<(), String> {
        if folder.is_some_and(|f| !self.local.own.folders.active().any(|(id, _)| id == f)) { return Err("that folder is not there any more".into()); }
        let mut c = Folders::default();
        c.places.insert(playlist.into(), Place { folder: folder.map(Into::into), at: self.local.own.folders.places.get(playlist).map_or(now, |p| now.max(p.at + 1)) });
        self.say_folders(mine, c)
    }

    /// A star or rating on a track, album or artist of this library.
    pub fn mark(&mut self, mine: &Mine, item: &Item, star: bool, rating: Option<u8>, now: i64) -> Result<(), String> {
        let mut m = Marks::default();
        let was = self.local.own.marks.get(&self.space).and_then(|m| m.items.get(&item.key()));
        m.items.insert(item.key(), Mark { star, rating, at: after(now, was.map(|w| w.at)) });
        if !m.valid() { return Err("not a mark".into()); }
        let n = Personal::marks(&self.space).ok_or("not a space")?;
        let here = self.local.own.marks.get(&self.space).cloned().unwrap_or_default();
        let merged = Self::write_own(mine, n.as_str(), &|there: Option<Marks>| here.merge(&there.unwrap_or_default()).merge(&m))?;
        self.local.own.marks.insert(self.space.clone(), merged);
        self.save()
    }

    /// A play on this device: a line in its own month's object when it
    /// counts (history::counts) and history is not paused. Whether it did.
    pub fn played(&mut self, mine: &Mine, device: &str, track: &str, at: i64, secs: u32) -> Result<bool, String> {
        let len = self.track(track).ok_or("no such track")?.length_s();
        self.heard(mine, device, TrackRef::new(&self.space, track), len, at, secs)
    }

    /// The same for a song of any library, or a catalogue's, `len` seconds long (0: not known).
    pub fn heard(&mut self, mine: &Mine, device: &str, track: TrackRef, len: u32, at: i64, secs: u32) -> Result<bool, String> {
        let from = self.local.own.settings.history_from;
        if self.local.own.settings.history_paused || at < from || !history::counts(len, secs) { return Ok(false); }
        let n = Personal::history(device, &history::month(at)).ok_or("not a device")?;
        let line = Play { at, track, secs, device: device.into() };
        let here = self.local.own.history.get(n.as_str()).cloned().unwrap_or_default();
        let mut merged = Vec::new();
        mine.0.update(n.as_str(), join_history, &mut |now| {
            let there = match now { Some(b) => history::decode(b).ok_or_else(|| format!("{} in your storage cannot be read, so it is left as it is", n.as_str()))?, None => Vec::new() };
            merged = history::merge(&history::merge(&here, &there), std::slice::from_ref(&line));
            merged.retain(|p| p.at >= from);
            if merged.len() > history::MAX_LINES { return Err("this month's history is full".to_string()); }
            Ok(Some(history::encode(&merged)))
        })?;
        self.local.own.history.insert(n.as_str().into(), merged);
        self.save()?;
        Ok(true)
    }

    /// What was listened to until now is forgotten, on every device: first the word that it
    /// is, which hides what another device still has, then the lines themselves.
    pub fn clear_history(&mut self, mine: &Mine, now: i64) -> Result<(), String> {
        self.change_settings(mine, now, &|s| s.history_from = s.history_from.max(now.saturating_add(1)))?;
        for n in self.local.own.history.keys().cloned().collect::<Vec<_>>() {
            mine.0.delete(&n)?;
            self.local.own.history.remove(&n);
        }
        self.save()
    }

    /// The queue, for another device to carry on (the later wins).
    pub fn set_queue(&mut self, mine: &Mine, q: Queue) -> Result<(), String> {
        if !q.valid() { return Err("not a queue".into()); }
        let n = Personal::queue();
        let merged = Self::write_own(mine, n.as_str(), &|there: Option<Queue>| match there { Some(there) => q.merge(&there), None => q.clone() })?;
        self.local.own.queue = Some(match &self.local.own.queue { Some(h) => h.merge(&merged), None => merged });
        self.save()
    }

    /// A person's own change of their settings, over what is stored: it
    /// stands however soon it follows another, and whatever the clocks say
    pub fn change_settings(&mut self, mine: &Mine, now: i64, change: &dyn Fn(&mut Settings)) -> Result<(), String> {
        let here = self.local.own.settings.clone();
        self.local.own.settings = Self::write_own(mine, Personal::settings().as_str(), &|there: Option<Settings>| {
            let mut s = there.map_or_else(|| here.clone(), |t| here.merge(&t));
            s.lookups = s.looks_up();
            s.changed = now.max(s.changed.saturating_add(1));
            change(&mut s);
            s
        })?;
        self.save()
    }

    /// Whether covers are looked up; none: the person has not said, and none is
    pub fn covers_chosen(&self) -> Option<bool> { self.local.own.covers.as_ref().map(|c| c.on) }

    /// The person's answer to it: the newest word, whatever the clocks say
    pub fn choose_covers(&mut self, mine: &Mine, on: bool, now: i64) -> Result<(), String> {
        let here = self.local.own.covers.clone();
        self.local.own.covers = Some(Self::write_own(mine, Personal::covers().as_str(), &|there: Option<Covers>| {
            let was = there.iter().chain(&here).map(|c| c.changed).max();
            Covers { on, changed: after(now, was) }
        })?);
        self.save()
    }

    pub fn set_settings(&mut self, mine: &Mine, s: Settings) -> Result<(), String> {
        let n = Personal::settings();
        let merged = Self::write_own(mine, n.as_str(), &|there: Option<Settings>| match there { Some(there) => s.merge(&there), None => s.clone() })?;
        self.local.own.settings = self.local.own.settings.merge(&merged);
        self.save()
    }
}

/// One kept file, whole on this device: reads its audio from its parts with
/// the one key it was given and nothing else (no storage, no library).
pub struct OfflineFile {
    dir: PathBuf,
    key: [u8; 32],
    object: String,
    // the stored object's length, kept header included
    size: u64,
    last: Mutex<Option<(u64, Arc<Vec<u8>>)>>,
}

impl OfflineFile {
    fn part(&self, i: u64) -> std::io::Result<Arc<Vec<u8>>> {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((n, p)) = last.as_ref() { if *n == i { return Ok(p.clone()); } }
        let disk = Disk::new(&self.dir, self.key).map_err(std::io::Error::other)?;
        let p = Arc::new(disk.get(&part_name(&self.object, i)).ok_or_else(|| std::io::Error::other("a part does not open"))?);
        *last = Some((i, p.clone()));
        Ok(p)
    }
}

/// A file no longer in storage that this device holds whole (`Music::lost_files`).
pub struct LostFile {
    content: String,
    original: OfflineFile,
    small: Option<OfflineFile>,
}

impl LostFile {
    pub fn store(&self, b: &dyn Blobs) -> Result<(), String> {
        for f in self.small.iter().chain([&self.original]) { b.put_reader(&f.object, &mut Parts { f, at: 0 })?; }
        Ok(())
    }
}

// a stored object as it was, kept header included, from this device's parts
struct Parts<'a> { f: &'a OfflineFile, at: u64 }
impl Read for Parts<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.at >= self.f.size { return Ok(0); }
        let part = self.f.part(self.at / PART)?;
        let off = (self.at % PART) as usize;
        if off >= part.len() { return Err(std::io::Error::other("a part cut short")); }
        let n = buf.len().min(part.len() - off);
        buf[..n].copy_from_slice(&part[off..off + n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl commonty_music_core::source::RangeSource for OfflineFile {
    fn size(&self) -> u64 { self.size.saturating_sub(kept::HEAD as u64) }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut done = 0;
        while done < buf.len() && at + (done as u64) < self.size() {
            let abs = kept::HEAD as u64 + at + done as u64;
            let (i, off) = (abs / PART, (abs % PART) as usize);
            let part = self.part(i)?;
            if off >= part.len() { return Err(std::io::Error::other("a part cut short")); }
            let n = (buf.len() - done).min(part.len() - off);
            buf[done..done + n].copy_from_slice(&part[off..off + n]);
            done += n;
        }
        Ok(done)
    }
}
