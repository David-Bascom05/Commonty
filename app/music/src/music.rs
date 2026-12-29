//! Music in the app (docs/design/music.md): the person's own library over
//! their storage (commonty-music-store), the `music` command for the
//! window, Import from the system's file dialog, the player on the
//! system's output (commonty-music-play) and the `photo:` scheme's
//! "/<token>/mu/<picture>" for covers, served from this device's sealed
//! copy. The page never holds a key or a path; it names tracks by their
//! random ids.
//!
//! Built here: the person's own library ("me") and a family's
//! (music_family.rs), importing files and folders (tags, covers, lyrics, the
//! small Opus copy), playing them. Not yet
//! (docs/design/music.md, Built and not yet): playing
//! while locked (the player is stopped and its queue dropped at a lock),
//! metered detection, downloads and the smart cache from the window, history.
use commonty_app_core::apps::own_file;
use commonty_app_device::device::{now, Device};
use commonty_music_core::access::Library as Whose;
use commonty_music_core::entry::{Track, TrackRef};
use commonty_music_core::rights::Standing;
use commonty_music_core::tags::{self, Tags};
use crate::music_family::space_of;
use crate::music_servers::Ask as _;
use commonty_music_play::{Error as PlayError, FileHandle, Item, Library as Items, LockedQueue, Player, RangeSource, Refused, Repeat, Sleep};
use commonty_shared_take::picked::{Picked, ReadSeek};
use commonty_music_store::mine::{FreeSong, FREE};
use commonty_music_store::{Blobs, CacheAsk, Mine, Music, OfflineFile, Quality};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

/// The person's own library's space.
pub(crate) const ME: &str = "me";
/// Most files one Import takes, and how deep a folder is walked.
const MOST_FILES: usize = 20_000;
const MOST_DEPTH: usize = 8;
const AUDIO: [&str; 10] = ["mp3", "flac", "ogg", "oga", "opus", "m4a", "aac", "wav", "aif", "aiff"];

#[derive(Clone)]
pub(crate) struct Opened {
    pub(crate) lib: Arc<RwLock<Music>>,
    token: String,
}
// by the device and the space
fn open() -> &'static Mutex<HashMap<(PathBuf, String), Opened>> {
    static OPEN: OnceLock<Mutex<HashMap<(PathBuf, String), Opened>>> = OnceLock::new();
    OPEN.get_or_init(Default::default)
}
// one library opened at a time
static OPENING: Mutex<()> = Mutex::new(());

// ---- what the player reads through -------------------------------------

/// Part of a track's audio and its whole length (the store's `track_range`,
/// with the device's storage behind it).
pub(crate) trait Backend: Send + Sync {
    fn range(&self, track: &str, q: Quality, start: u64, len: u64) -> Result<(Vec<u8>, u64), String>;
    /// Whether the network is there: asked once a read failed.
    fn up(&self) -> bool { true }
    /// Another library whose songs are in the queue too, and what reads it.
    fn other(&self, _space: &str) -> Option<Other> { None }
}
/// A library, and what reads its songs.
pub(crate) type Other = (Arc<RwLock<Music>>, Arc<dyn Backend>);

struct Bytes {
    backend: Arc<dyn Backend>,
    track: String,
    q: Quality,
    size: u64,
}
impl RangeSource for Bytes {
    fn size(&self) -> u64 { self.size }
    fn far(&self) -> bool { true }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut done = 0;
        while done < buf.len() && at + (done as u64) < self.size {
            let (got, _) = crate::music_remote::unless_away(&|| self.backend.up(), || self.backend.range(&self.track, self.q, at + done as u64, (buf.len() - done) as u64).map_err(crate::music_remote::unread))?;
            if got.is_empty() { break; }
            buf[done..done + got.len()].copy_from_slice(&got);
            done += got.len();
        }
        Ok(done)
    }
}

struct Handle {
    backend: Arc<dyn Backend>,
    track: String,
    q: Quality,
}
impl FileHandle for Handle {
    fn open(&self) -> std::io::Result<Arc<dyn RangeSource>> {
        let (_, size) = crate::music_remote::unless_away(&|| self.backend.up(), || self.backend.range(&self.track, self.q, 0, 1).map_err(crate::music_remote::unread))?;
        Ok(Arc::new(Bytes { backend: self.backend.clone(), track: self.track.clone(), q: self.q, size }))
    }
}

/// A file kept whole on this device, read with its own key alone: it plays
/// with storage out of reach and with Commonty locked (T19).
struct Kept(Arc<OfflineFile>);
impl FileHandle for Kept {
    fn open(&self) -> std::io::Result<Arc<dyn RangeSource>> { Ok(self.0.clone()) }
    fn plays_on(&self) -> bool { true }
}

/// What a locked device has in place of storage: nothing.
pub(crate) struct NoStorage;
impl Backend for NoStorage {
    fn range(&self, _: &str, _: Quality, _: u64, _: u64) -> Result<(Vec<u8>, u64), String> { Err("Commonty is locked".into()) }
}

/// The open library as the player's maker of queue items. A track kept
/// whole here plays from its kept parts; `offline_only` makes no item of
/// any other (what a lock leaves the player).
pub(crate) struct Maker {
    pub(crate) lib: Arc<RwLock<Music>>,
    pub(crate) backend: Arc<dyn Backend>,
    pub(crate) offline_only: bool,
    // where episodes and other servers' songs made ready are, for this sitting
    pub(crate) ready: Option<commonty_app_device::sitting::Sitting>,
}
impl Items for Maker {
    fn item(&self, r: &TrackRef) -> Result<Item, PlayError> {
        // a podcast episode: from the web by ranges, nothing of the library in it
        if r.space == crate::music_podcast::SPACE { return self.ready.as_ref().and_then(|s| crate::music_podcast::item(r, s, &crate::music_remote::net_of(s.device()))).ok_or_else(|| PlayError::Broken("that episode is not ready".into())); }
        let here = self.lib.read().unwrap_or_else(|e| e.into_inner()).space() == r.space;
        let (lib, backend) = if here { (self.lib.clone(), self.backend.clone()) } else {
            self.backend.other(&r.space).ok_or_else(|| PlayError::Unsupported("a track of another library".into()))?
        };
        let lib = lib.read().unwrap_or_else(|e| e.into_inner());
        let track: Track = lib.track(&r.id).cloned().ok_or_else(|| PlayError::Broken("no such track".into()))?;
        let handle = |q| -> Option<Arc<dyn FileHandle>> {
            match lib.offline_file(&r.id, q) {
                Some(f) => Some(Arc::new(Kept(Arc::new(f)))),
                None if self.offline_only => None,
                None => Some(Arc::new(Handle { backend: backend.clone(), track: r.id.clone(), q })),
            }
        };
        let original = handle(Quality::Original).ok_or_else(|| PlayError::Unsupported("not kept on this device".into()))?;
        let small = if track.small.is_some() { handle(Quality::Small) } else { None };
        Ok(Item { track_ref: r.clone(), original, small, track })
    }
}

/// No library is open.
struct Nothing;
impl Items for Nothing {
    fn item(&self, _: &TrackRef) -> Result<Item, PlayError> { Err(PlayError::Unsupported("no library is open".into())) }
}

struct DeviceBackend {
    app: tauri::AppHandle,
    lib: Arc<RwLock<Music>>,
    space: String,
}
impl Backend for DeviceBackend {
    fn range(&self, track: &str, q: Quality, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
        use tauri::Manager;
        let device = self.app.state::<Device>();
        device.unlocked_here()?;
        let from = reader(&device, &self.space);
        read_free(&self.lib, from.as_ref(), |m, b| m.track_range(b, track, q, start, len))
    }
    // locked, it is not the network that is missing
    fn up(&self) -> bool {
        use tauri::Manager;
        let device = self.app.state::<Device>();
        device.unlocked_here().is_err() || crate::music_remote::up_of(&device)()
    }
    fn other(&self, space: &str) -> Option<Other> {
        use tauri::Manager;
        let lib = opened_in(&self.app.state::<Device>(), space).ok()?.lib;
        Some((lib.clone(), Arc::new(DeviceBackend { app: self.app.clone(), lib, space: space.into() })))
    }
}

// ---- the player ---------------------------------------------------------

/// What is cast now and the speakers last found (by id).
struct Casting { cast: Option<crate::music_cast::Cast>, found: Vec<commonty_music_cast::found::Renderer> }
fn casting() -> &'static Mutex<Casting> {
    static C: OnceLock<Mutex<Casting>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Casting { cast: None, found: Vec::new() }))
}

fn cast_json(c: &Casting) -> Value {
    json!({ "found": c.found.iter().map(|r| json!({ "id": r.id, "name": r.name, "model": r.model, "sonos": r.sonos })).collect::<Vec<_>>(),
        "to": c.cast.as_ref().map(|k| k.renderer.id.clone()) })
}

fn hex_id() -> Result<String, String> { Ok(hex::encode(commonty_storage::crypto::random_bytes::<8>().map_err(|e| e.to_string())?)) }

fn player_slot() -> &'static Mutex<Option<Arc<Player>>> {
    static P: OnceLock<Mutex<Option<Arc<Player>>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// The player there is, for the phone's controls (music_phone.rs).
#[cfg(target_os = "android")]
pub(crate) fn the_player() -> Option<Arc<Player>> { player_slot().lock().unwrap_or_else(|e| e.into_inner()).clone() }

/// The queue's songs in the words the phone shows; none when Commonty is locked.
#[cfg(target_os = "android")]
pub(crate) fn songs_for_the_phone(s: &commonty_app_device::sitting::Sitting, queue: &[TrackRef]) -> Option<Vec<Value>> {
    Some(crate::music_phone::songs(&|r| words_of(s.device(), r), queue, &|id| crate::music_podcast::who(id, s)))
}

/// A cover by the name the window has for it.
#[cfg(target_os = "android")]
pub(crate) fn cover_for_the_phone(device: &Device, art: &str) -> Option<Vec<u8>> {
    let token = opened(device).ok()?.token.clone();
    device.music_art(&if art.starts_with("mr/") { format!("/{token}/{art}") } else { format!("/{token}/mu/{art}") }).ok()
}

/// Why nothing plays, in the words the player shows when no sound output opened.
fn no_output(detail: &str) -> String {
    let how = if cfg!(target_os = "linux") { " Music plays through ALSA: with PipeWire or PulseAudio the ALSA plug-in has to be installed (pipewire-alsa, or pulseaudio's ALSA plug-in) and a sound device present." } else { "" };
    format!("Music could not open a sound output on this computer, so nothing can play.{how} ({detail})")
}

/// How loud the person has it, in hundredths, for a player opened later too.
static VOLUME: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(100);
/// The samples' part for a slider's place: an ear hears the half of it as about half.
fn loudness(hundredths: u8) -> f32 { (f32::from(hundredths.min(100)) / 100.0).powi(2) }

fn player(device: &Device) -> Result<Arc<Player>, String> {
    player_from(device, || {
        let out = commonty_music_play::CpalOutput::open_default().map_err(|e| no_output(&e.to_string()))?;
        Ok(Box::new(out) as Box<dyn commonty_music_play::Output>)
    })
}

/// The player, made on `out` if there is none. One made while the device is
/// locked is locked out: it holds nothing and takes nothing until an unlock
/// (it is in the slot before the look, so a lock after it finds and locks it)
fn player_from(device: &Device, out: impl FnOnce() -> Result<Box<dyn commonty_music_play::Output>, String>) -> Result<Arc<Player>, String> {
    let p = {
        let mut slot = player_slot().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = slot.as_ref() { return Ok(p.clone()); }
        let p = Arc::new(Player::new(out()?, now()).map_err(|e| no_output(&e.to_string()))?);
        p.set_volume(loudness(VOLUME.load(std::sync::atomic::Ordering::Relaxed)));
        *slot = Some(p.clone());
        p
    };
    plays_as_known(device);
    crate::music_sound::apply(device, &p);
    #[cfg(any(target_os = "linux", windows))]
    crate::music_keys::offer(&p);
    if device.unlocked_here().is_err() { p.lock_out(); }
    look_at_network(device);
    Ok(p)
}

/// How long what the system said of the network is taken as so.
const NETWORK_FOR: std::time::Duration = std::time::Duration::from_secs(10);
/// What was last found, and when it was asked: metered or not, and whether the original plays all the same.
#[derive(Default)]
struct NetworkNow { asked: Option<std::time::Instant>, metered: bool, original_on_data: bool }
impl commonty_app_device::sitting::OfSitting for NetworkNow {
    const APP: &'static str = "music";
}

/// The player is told whether the network is metered, for which copy it plays
/// (music.md, Quality): asked behind the screen, as often as somebody presses
/// or looks at what plays, at most every `NETWORK_FOR`
fn look_at_network(device: &Device) {
    let due = |n: &mut NetworkNow| {
        let due = n.asked.is_none_or(|t| t.elapsed() >= NETWORK_FOR);
        if due { n.asked = Some(std::time::Instant::now()); }
        due
    };
    if device.this_sitting().and_then(|s| s.memory(due)) != Some(true) { return; }
    device.behind("music", |s| {
        let metered = crate::music_network::metered();
        let on_data = opened(s.device()).is_ok_and(|o| o.lib.read().unwrap_or_else(|e| e.into_inner()).settings().original_on_data);
        s.memory(|n: &mut NetworkNow| (n.metered, n.original_on_data) = (metered, on_data));
        plays_as_known(s.device());
    });
}

/// The player there is, by what was last found.
fn plays_as_known(device: &Device) {
    let player = player_slot().lock().unwrap_or_else(|e| e.into_inner()).clone();
    let known = device.this_sitting().and_then(|s| s.memory(|n: &mut NetworkNow| (n.metered, n.original_on_data)));
    if let (Some(p), Some((metered, on_data))) = (player, known) { plays_by(&p, metered, on_data); }
}

fn plays_by(p: &Player, metered: bool, original_on_data: bool) {
    p.set_network(commonty_music_play::quality::Network { metered });
    let _ = p.set_original_on_data(original_on_data); // locked: it takes nothing until the unlock's own look
}

fn refused(r: Refused) -> String {
    match r {
        Refused::Locked => "Commonty is locked".into(),
        Refused::NotInQueue => "that track is not in the queue".into(),
        Refused::Empty => "nothing is queued".into(),
        Refused::Mismatch => "that queue does not fit".into(),
    }
}

/// The device locked: the library goes, and only a queue that can plays on (`lock_player`).
pub fn forget(device: &Device) {
    let lib = {
        let mut all = open().lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|(dir, space), _| *dir != device.dir || space == ME);
        all.remove(&(device.dir.clone(), ME.into())).map(|o| o.lib)
    };
    // what is cast stops with its address, and what a lock must not keep is let go
    crate::music_cast::Cast::lock(&mut casting().lock().unwrap_or_else(|e| e.into_inner()).cast);
    let player = player_slot().lock().unwrap_or_else(|e| e.into_inner()).clone();
    // the queue and the place in its song, kept as the lock begins (Music's saves work while locking)
    if let Some(q) = player.as_ref().and_then(|p| crate::music_queue::of(&p.snapshot(), now_ms() as i64)) {
        let _ = crate::music_queue::write(device, &q);
    }
    let queued: Vec<String> = player.as_ref().map(|p| p.snapshot().queue.into_iter().map(|t| t.id).collect()).unwrap_or_default();
    // the player first: the queue that plays on is the one whose token the server holds
    if let Some(p) = &player { lock_player(p, lib); }
    // the Subsonic server keeps the queue's tracks kept whole while that queue is alive, and lets the library go
    crate::music_server::locked(device, &queued, player.as_ref().map(|p| p.alive()));
    #[cfg(target_os = "android")]
    crate::music_phone::look();
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// What tells one kept queue from another: its tracks in play order, where, shuffle, repeat, playing
type KeptKey = (Vec<TrackRef>, usize, bool, commonty_music_play::Repeat, bool);

/// What was last kept of the queue this sitting, and whether it came back
#[derive(Default)]
struct QueueKept {
    restored: bool,
    at_ms: u64,
    last: Option<KeptKey>,
    // work behind the window looks at the player
    watched: bool,
    // held while the queue is written
    one: Arc<Mutex<()>>,
}
impl commonty_app_device::sitting::OfSitting for QueueKept {
    const APP: &'static str = "music";
}

fn kept_key(s: &commonty_music_play::State) -> KeptKey {
    (s.order.iter().filter_map(|&i| s.queue.get(i).cloned()).collect(), s.at, s.shuffle, s.repeat, s.playing)
}

/// The kept queue back, paused at its place and built afresh from the open
/// library, once a sitting and only into a player with no queue: one that
/// plays is never changed under it. Played out while locked: from its first song
fn restore_queue(device: &Device, sitting: &commonty_app_device::sitting::Sitting, lib: &Arc<RwLock<Music>>, backend: Arc<dyn Backend>,
    make: &dyn Fn() -> Result<Arc<Player>, String>, between: &dyn Fn()) {
    let began = device.sitting();
    if sitting.memory(|k: &mut QueueKept| std::mem::replace(&mut k.restored, true)) != Some(false) { return; }
    let existing = player_slot().lock().unwrap_or_else(|e| e.into_inner()).clone();
    if existing.as_ref().is_some_and(|p| !p.snapshot().queue.is_empty()) { return; }
    let from_start = existing.as_ref().is_some_and(|p| p.take_played_out());
    let Some(q) = crate::music_queue::read(device) else { return };
    let state = {
        let l = lib.read().unwrap_or_else(|e| e.into_inner());
        crate::music_queue::state(&q, &|t| if t.space == l.space() { l.track(&t.id).is_some() } else { words_of(device, t).is_some() }, from_start)
    };
    let Some(state) = state else { return };
    between();
    // the sound output is opened only when there is a queue to show
    let Ok(p) = existing.map_or_else(make, Ok) else { return };
    // a lock since the look: none of it goes in. A lock from here on finds the
    // player in its slot and locks it, and a locked player takes no queue
    if device.sitting() != began { return; }
    restore_into(&p, lib, backend, &state);
    let key = kept_key(&p.snapshot());
    sitting.memory(|k: &mut QueueKept| { k.last = Some(key); k.at_ms = now_ms(); });
}

pub(crate) fn restore_into(p: &Player, lib: &Arc<RwLock<Music>>, backend: Arc<dyn Backend>, state: &commonty_music_play::State) {
    if let Ok(queue) = LockedQueue::build(&Maker { lib: lib.clone(), backend, offline_only: false, ready: None }, &state.queue) {
        let _ = p.restore(queue, state);
    }
}

/// The queue saved at a pause and a song change, which goes up to the boxes;
/// any other change of it, and the place every `every_ms` while playing, kept
/// on this device alone. Behind the window, never waiting on a sync
fn save_queue_state(device: &Device, sitting: &commonty_app_device::sitting::Sitting, every_ms: u64) {
    let Some(p) = player_slot().lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let s = p.snapshot();
    let (key, at) = (kept_key(&s), now_ms());
    let up = sitting.memory(|k: &mut QueueKept| {
        let changed = k.last.as_ref() != Some(&key);
        if !changed && !(s.playing && at.saturating_sub(k.at_ms) >= every_ms) { return None; }
        let up = k.last.as_ref().is_none_or(|was| was.1 != key.1 || was.0.get(was.1) != key.0.get(key.1) || (was.4 && !key.4));
        k.last = Some(key);
        k.at_ms = at;
        Some(up)
    }).flatten();
    let Some(up) = up else { return };
    let Some(one) = sitting.memory(|k: &mut QueueKept| k.one.clone()) else { return };
    device.behind("music", move |s| {
        // one at a time, each with the queue as it is then: the last written is the newest
        let _one = one.lock().unwrap_or_else(|e| e.into_inner());
        let Some(q) = crate::music_queue::of(&p.snapshot(), now_ms() as i64) else { return };
        let done = if up { crate::music_queue::write(s.device(), &q) } else { crate::music_queue::keep_here(s.device(), &q) };
        if let Err(e) = done { eprintln!("music: {e}"); }
    });
}

fn playing() -> bool {
    player_slot().lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|p| p.status().playing)
}

/// Looks at the player while it plays, whichever page is open: one a
/// sitting at most, gone at a pause and at a lock
fn keep_while_playing(sitting: &commonty_app_device::sitting::Sitting, look_ms: u64, every_ms: u64) {
    let begin = |s: &commonty_app_device::sitting::Sitting| playing() && s.memory(|k: &mut QueueKept| std::mem::replace(&mut k.watched, true)) == Some(false);
    if !begin(sitting) { return; }
    let began = sitting.device().behind("music", move |s| loop {
        std::thread::sleep(std::time::Duration::from_millis(look_ms));
        if !s.now() { return; }
        // asked first, so that the pause this ends at is saved
        let plays = playing();
        save_queue_state(s.device(), s, every_ms);
        #[cfg(target_os = "android")]
        crate::music_phone::show(s);
        if !plays {
            s.memory(|k: &mut QueueKept| k.watched = false);
            // played again just now: this one goes on, unless another began
            if !begin(s) { return; }
        }
    });
    if !began { sitting.memory(|k: &mut QueueKept| k.watched = false); }
}

/// The app closes: the queue as it is now goes with the last send
pub(crate) fn closing(device: &Device) {
    let player = player_slot().lock().unwrap_or_else(|e| e.into_inner()).clone();
    let Some(q) = player.and_then(|p| crate::music_queue::of(&p.snapshot(), now_ms() as i64)) else { return };
    if let Err(e) = crate::music_queue::write(device, &q) { eprintln!("music: {e}"); }
}

/// This device is no longer a member of the account: a queue playing on
/// after a lock drops its keys, the Subsonic server streams nothing, a cast
/// ends and the open library goes
pub fn revoked() {
    open().lock().unwrap_or_else(|e| e.into_inner()).clear();
    crate::music_server::revoked();
    crate::music_cast::Cast::lock(&mut casting().lock().unwrap_or_else(|e| e.into_inner()).cast);
    if let Some(p) = player_slot().lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        p.lock_out();
        // what they listened to is not the next person's
        p.listened();
    }
    #[cfg(target_os = "android")]
    crate::music_phone::look();
}

/// Commonty locked. A queue plays on, within the queue, whose every track is
/// kept whole on this device (given offline handles, each with one file's key)
/// or a public file of the web, which has no key: a podcast, a catalogue's
/// song. Any other queue is dropped with its keys and the player stops.
pub(crate) fn lock_player(p: &Player, lib: Option<Arc<RwLock<Music>>>) {
    if p.status().locked { return; }
    let on = match lib {
        Some(lib) => p.lock_on(&Maker { lib, backend: Arc::new(NoStorage), offline_only: true, ready: None }),
        None => p.lock_on(&Nothing),
    };
    if on.is_err() { p.lock_out(); }
}

/// The smart cache keeps what is queued (the playing track first), behind
/// the window: each in turn, within the cap, so a lock finds it whole.
fn keep_queue(on: &Device, lib: Arc<RwLock<Music>>, ids: Vec<String>) {
    on.behind("music", move |s| {
        let device = s.device();
        let store = Store(device);
        let refs: Vec<TrackRef> = ids.iter().map(|id| TrackRef::new(ME, id)).collect();
        let _ = lib.write().unwrap_or_else(|e| e.into_inner()).cache_queue(&refs);
        for id in &ids {
            if device.unlocked_here().is_err() { return; }
            let now = now() as i64;
            let object = lib.write().unwrap_or_else(|e| e.into_inner())
                .cache_start(&store, id, Quality::Original, now, commonty_music_store::CACHE_PHONE, CacheAsk { jamendo: false, in_queue: true });
            let Ok(Some(object)) = object else { continue };
            let mut i = 0;
            loop {
                if device.unlocked_here().is_err() { return; }
                match lib.read().unwrap_or_else(|e| e.into_inner()).download_part(&store, &object, i) {
                    Ok(false) => i += 1,
                    _ => break,
                }
            }
        }
    });
}

// ---- what the window sees ----------------------------------------------

pub(crate) fn text_of(t: &Tags) -> (String, String, String) {
    (t.title.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "Untitled".into()), t.artists.join(", "), t.album.clone().unwrap_or_default())
}

fn song(t: &Track) -> Value {
    let (title, artist, album) = text_of(&t.tags());
    json!({ "id": t.id, "title": title, "artist": artist, "album": album, "ms": t.length_ms, "art": t.art, "lyrics": t.lyrics, "added": t.added })
}

fn status_json(p: &Player, ready: Option<&commonty_app_device::sitting::Sitting>) -> Value {
    let s = p.status();
    let snap = p.snapshot();
    // a podcast episode playing: what the bar shows of it
    let podcast = s.track.as_ref().filter(|t| t.space == crate::music_podcast::SPACE).and_then(|t| ready.and_then(|s| crate::music_podcast::who(&t.id, s)))
        .map(|w| crate::music_podcast::look(&w));
    json!({
        "podcast": podcast,
        "track": s.track.map(|t| t.id), "at": s.at, "ms": s.position_ms, "length": s.length_ms, "playing": s.playing, "speed": s.speed,
        "radio": ready.and_then(|s| s.memory(|r: &mut Going| r.0.as_ref().is_some_and(|r| r.of.is()))).unwrap_or(false),
        // a song put in by hand is not of what the rest plays from
        "from": ready.filter(|_| !s.by_hand).and_then(|s| s.memory(|f: &mut PlayingFrom| f.0.as_ref().filter(|(of, _)| of.is()).map(|(_, v)| v.clone()))).flatten(),
        "locked": s.locked, "shuffle": snap.shuffle, "repeat": format!("{:?}", snap.repeat).to_lowercase(),
        "queue": snap.queue.iter().map(|t| &t.id).collect::<Vec<_>>(), "order": snap.order,
        "sleep": match s.sleep {
            Sleep::Off => Value::Null,
            Sleep::At(_) => json!({ "left": s.sleep_left_ms }),
            Sleep::Song => json!({ "at": "song" }),
            Sleep::Album => json!({ "at": "album" }),
        },
        "error": s.last_error.map(|(_, e)| e),
    })
}

/// A playlist from pasted or picked text: each line matched to a song of
/// this library, with how it was matched and how sure, for the person to
/// look over before anything is saved.
pub(crate) fn read_playlist(m: &Music, text: &str) -> Result<Value, String> {
    let got = commonty_music_core::import::read(text)?;
    let matcher = commonty_music_core::matching::Matcher::new(m.tracks().map(|t| (TrackRef::new(ME, &t.id), t)));
    let lines: Vec<Value> = got.lines.iter().map(|w| {
        let hit = matcher.find(w);
        let (title, by, _) = hit.as_ref().and_then(|h| m.track(&h.track.id)).map_or_else(Default::default, |t| text_of(&t.tags()));
        json!({
            "title": w.title, "artist": w.artist,
            "match": hit.as_ref().map(|h| json!({ "id": h.track.id, "how": format!("{:?}", h.how).to_lowercase(), "sure": h.sure, "title": title, "by": by })),
        })
    }).collect();
    Ok(json!({ "name": got.name, "lines": lines }))
}

/// The songs the person kept (those this library has, in the order given),
/// saved as a playlist of their own.
pub(crate) fn save_playlist(m: &mut Music, mine: &Mine, name: &str, ids: &[&str], shared: &Families, now: i64) -> Result<Value, String> {
    if name.trim().is_empty() { return Err("name the playlist".into()); }
    let mut p = Music::new_playlist(name.trim(), now)?;
    p.tracks = ids.iter().map(|id| listed(id, shared)).filter(|r| r.space != ME || m.track(&r.id).is_some()).collect();
    let (id, kept) = (p.id.clone(), p.tracks.len());
    m.save_playlist(mine, p)?;
    Ok(json!({ "id": id, "songs": kept }))
}

/// How the window names a catalogue's song: "source/record/song". An id of the library has no "/".
pub(crate) fn free_key(f: &FreeSong) -> String { format!("{}/{}/{}", f.source, f.record, f.song) }
fn free_parts(id: &str) -> Option<(&str, &str, &str)> {
    let mut p = id.splitn(3, '/');
    Some((p.next()?, p.next()?, p.next()?))
}
/// Which of the songs pressed are a family's, by their ids: they are random, so an id is one song's.
pub(crate) type Families = BTreeMap<String, String>;
/// A song as a playlist names it: one of a library, or a catalogue's.
pub(crate) fn listed(id: &str, shared: &Families) -> TrackRef {
    match free_parts(id) {
        Some((source, record, song)) => TrackRef::new(FREE, &FreeSong::id(source, record, song)),
        None => TrackRef::new(shared.get(id).map_or(ME, String::as_str), id),
    }
}
pub(crate) fn free_json(f: &FreeSong) -> Value {
    let art = f.cover.then(|| format!("mr/{}/{}", f.source, f.record));
    json!({ "id": free_key(f), "title": f.title, "artist": if f.by.is_empty() { &f.maker } else { &f.by }, "album": f.album, "ms": f.seconds.map(|s| s * 1000), "art": art,
        "song": f.song, "record": { "kind": "album", "source": f.source, "id": f.record, "title": f.album, "by": f.maker, "art": art, "licence": f.licence, "link": f.link } })
}

/// The catalogues' songs among `ids` as playlists keep them, asked for before the library is held.
pub(crate) fn free_songs(ids: &Value, m: &RwLock<Music>, shelf: &crate::catalogue::shelf::Shelf, now: i64) -> Result<Vec<FreeSong>, String> {
    ids.as_array().into_iter().flatten().filter_map(|v| free_parts(v.as_str()?)).filter(|(s, r, x)| !m.read().unwrap_or_else(|e| e.into_inner()).free().items.contains_key(&FreeSong::id(s, r, x))).map(|(source, record, song)| {
        let (f, s) = shelf.song(source, record, song)?;
        Ok(FreeSong { source: f.source, record: f.id, song: s.id, title: s.title, by: s.by, seconds: s.seconds, bytes: s.bytes, mime: s.mime, album: f.title, maker: f.by, cover: f.cover, licence: f.licence, link: f.link, at: now })
    }).collect()
}

/// What plays of the songs pressed: those of the library as they are, a catalogue's made ready with
/// nobody asked. And the record of the one it begins with, if it is of one.
fn to_play(ids: &[&str], start: usize, m: &RwLock<Music>, shared: &Families, shelf: &crate::catalogue::shelf::Shelf, ready: &dyn crate::music_podcast::Ready) -> Result<(Vec<TrackRef>, Option<crate::catalogue::Found>), String> {
    use crate::catalogue::{Found, Kind, Page, Song};
    let mut began = None;
    let agent = crate::music_remote::new_agent(true);
    let refs = ids.iter().enumerate().map(|(i, id)| {
        let Some((source, record, song)) = free_parts(id) else { return Ok(listed(id, shared)) };
        let kept = m.read().unwrap_or_else(|e| e.into_inner()).free().items.get(&FreeSong::id(source, record, song)).cloned();
        // not kept yet: pressed while it was being added
        let (found, song) = match kept {
            Some(f) => (Found { source: f.source, kind: Kind::Album, id: f.record, title: f.album, by: f.maker, cover: f.cover, licence: f.licence, link: f.link }, Song { id: f.song, title: f.title, by: f.by, seconds: f.seconds, bytes: f.bytes, mime: f.mime }),
            None => shelf.song(source, record, song)?,
        };
        if i == start { began = Some(found.clone()); }
        let page = Page { found, songs: Vec::new(), near: None };
        let stream = shelf.stream(&page, &song).ok_or("that song is not there any more")?;
        Ok(crate::catalogue::ready_by(&agent, &page, &[(song, stream)], None, ready)?.0.remove(0))
    }).collect::<Result<Vec<_>, String>>()?;
    Ok((refs, began))
}

/// What the window does with playlists and their folders. Answers the id of what was made or changed.
pub(crate) fn change_playlists(m: &mut Music, mine: &Mine, action: &Value, shared: &Families, now: i64) -> Result<Value, String> {
    let word = |k: &str| action[k].as_str().map(str::trim).filter(|s| !s.is_empty());
    let id = word("id");
    let named = || word("name").ok_or("give it a name".to_string());
    let songs = |m: &Music| -> Vec<TrackRef> { action["tracks"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|id| listed(id, shared)).filter(|r| if r.space == FREE { m.free().items.contains_key(&r.id) } else if r.space != ME { true } else { m.track(&r.id).is_some() }).collect() };
    // a playlist changed: this change is the newest word on it
    let change = |m: &mut Music, mine: &Mine, with: &dyn Fn(&mut commonty_music_store::mine::Playlist)| -> Result<Value, String> {
        let mut p = m.playlist(id.unwrap_or_default()).filter(|p| !p.deleted).cloned().ok_or("that playlist is not there any more")?;
        with(&mut p);
        p.changed = now.max(p.changed + 1);
        m.save_playlist(mine, p)?;
        Ok(json!({ "id": id }))
    };
    let folder = |m: &Music| m.folders().active().find(|(i, _)| Some(i.as_str()) == id).map(|(i, f)| (i.clone(), f.name.clone())).ok_or("that folder is not there any more".to_string());
    match action["op"].as_str() {
        Some("new") => {
            // a folder removed on another device meanwhile: the playlist is made all the same, outside it
            let folder = word("folder").filter(|f| m.folders().active().any(|(id, _)| id == f));
            let mut p = Music::new_playlist(named()?, now)?;
            p.tracks = songs(m);
            let id = p.id.clone();
            m.save_playlist(mine, p)?;
            if let Some(f) = folder { m.place_playlist(mine, &id, Some(f), now)?; }
            Ok(json!({ "id": id }))
        }
        Some("add") => { let more = songs(m); change(m, mine, &|p| p.tracks.extend(more.iter().cloned())) }
        // the song at a place; where another device changed the list meanwhile, the same song
        // nearest to it, and one already taken out there is out
        Some("take") => {
            let (at, song) = (action["at"].as_u64().ok_or("no place")? as usize, listed(word("song").ok_or("no song")?, shared));
            let tracks = m.playlist(id.unwrap_or_default()).filter(|p| !p.deleted).map(|p| &p.tracks).ok_or("that playlist is not there any more")?;
            match (0..tracks.len()).filter(|i| tracks[*i] == song).min_by_key(|i| i.abs_diff(at)) {
                Some(at) => change(m, mine, &|p| { p.tracks.remove(at); }),
                None => Ok(json!({ "id": id })),
            }
        }
        // the song seen at a place to another; where the list changed meanwhile, the same song nearest to it
        Some("move") => {
            let (at, to, song) = (action["at"].as_u64().ok_or("no place")? as usize, action["to"].as_u64().ok_or("no place")? as usize, listed(word("song").ok_or("no song")?, shared));
            let tracks = m.playlist(id.unwrap_or_default()).filter(|p| !p.deleted).map(|p| &p.tracks).ok_or("that playlist is not there any more")?;
            match (0..tracks.len()).filter(|i| tracks[*i] == song).min_by_key(|i| i.abs_diff(at)) {
                Some(at) => change(m, mine, &|p| { let t = p.tracks.remove(at); p.tracks.insert(to.min(p.tracks.len()), t); }),
                None => Ok(json!({ "id": id })),
            }
        }
        Some("rename") => { let name = named()?; change(m, mine, &|p| p.name = name.into()) }
        Some("remove") => change(m, mine, &|p| p.deleted = true),
        Some("place") => { m.place_playlist(mine, id.ok_or("no playlist")?, word("folder"), now)?; Ok(json!({ "id": id })) }
        Some("newFolder") => Ok(json!({ "id": m.add_folder(mine, named()?, now)? })),
        Some("renameFolder") => { let (id, _) = folder(m)?; m.name_folder(mine, &id, named()?, false, now)?; Ok(json!({ "id": id })) }
        Some("removeFolder") => { let (id, name) = folder(m)?; m.name_folder(mine, &id, &name, true, now)?; Ok(json!({ "id": id })) }
        _ => Err("not something Music does".into()),
    }
}

// a saved record, as a catalogue's own answer gives one
fn saved_json(r: &commonty_music_store::mine::Record) -> Value {
    json!({ "kind": "album", "source": r.source, "id": r.id, "title": r.title, "by": r.by, "art": r.cover.then(|| format!("mr/{}/{}", r.source, r.id)) })
}

/// What other devices wrote, read with the library free (nothing is held while storage is asked) and
/// then taken in, also when this device changed the library meanwhile: the change is kept and what
/// was added elsewhere shows now.
pub(crate) fn refresh_library(lib: &RwLock<Music>, b: &dyn Blobs, mine: &Mine, now: i64) -> Result<(), String> {
    let from = lib.read().unwrap_or_else(|e| e.into_inner()).snapshot();
    let got = Music::fetch(from, b, mine)?;
    lib.write().unwrap_or_else(|e| e.into_inner()).apply(got, &nobody, now)?;
    Ok(())
}

/// The library as the window draws it: every song, the albums and artists
/// they group into, the person's playlists.
pub(crate) fn library_json(lib: &Music, token: &str) -> Value { shown_json(lib, lib, &|_| None, token) }

/// The library `shown`, and the person's own things (`lib`): playlists hold songs of any library, and
/// `other` gives the words of one that is not in the library shown.
pub(crate) fn shown_json(shown: &Music, lib: &Music, other: &dyn Fn(&TrackRef) -> Option<Value>, token: &str) -> Value {
    let g = shown.grouped();
    let mut songs: Vec<Value> = shown.tracks().map(song).collect();
    songs.sort_by_key(|s| s["title"].as_str().unwrap_or_default().to_lowercase());
    let albums: Vec<Value> = g.albums.values().map(|a| json!({
        "id": a.key.id(), "title": a.title, "artist": a.artist, "year": a.year, "art": a.art, "ms": a.length_ms,
        "tracks": a.tracks, "added": a.added,
    })).collect();
    let artists: Vec<Value> = g.artists.values().map(|a| json!({ "id": a.key, "name": a.name, "albums": a.albums.len(), "tracks": a.tracks })).collect();
    let free = |t: &TrackRef| (t.space == FREE).then(|| lib.free().items.get(&t.id)).flatten();
    let named: BTreeMap<&str, &FreeSong> = lib.playlists().flat_map(|p| &p.tracks).filter_map(|t| Some((t.id.as_str(), free(t)?))).collect();
    // the songs of playlists that are in another library than the one shown
    let far: BTreeMap<&TrackRef, Value> = lib.playlists().flat_map(|p| &p.tracks).filter(|t| t.space != FREE && t.space != shown.space()).collect::<BTreeSet<_>>().into_iter()
        .filter_map(|t| Some((t, if t.space == lib.space() { song(lib.track(&t.id)?) } else { other(t)? }))).collect();
    let playlists: Vec<Value> = lib.playlists().map(|p| json!({
        "id": p.id, "name": p.name, "tracks": p.tracks.iter().filter_map(|t| if t.space == shown.space() || far.contains_key(t) { Some(t.id.clone()) } else { free(t).map(free_key) }).collect::<Vec<_>>(), "folder": lib.folders().of(&p.id),
    })).collect();
    let mut folders: Vec<(&String, &str)> = lib.folders().active().map(|(id, f)| (id, f.name.as_str())).collect();
    folders.sort_by_key(|(id, name)| (name.to_lowercase(), *id));
    let folders: Vec<Value> = folders.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect();
    json!({ "token": token, "covers": lib.covers_chosen(), "listened": lib.listened_any(), "songs": songs, "albums": albums, "artists": artists, "playlists": playlists, "free": named.into_values().map(free_json).chain(far.values().cloned()).collect::<Vec<_>>(), "folders": folders, "saved": lib.saved().active().into_iter().map(saved_json).collect::<Vec<_>>(), "loose": g.loose, "trash": lib.trash().len() })
}

/// What is in Trash, the newest there first.
fn trash_json(lib: &Music) -> Value {
    let mut all = lib.trash();
    all.sort_by_key(|(t, at)| (std::cmp::Reverse(*at), t.id.clone()));
    json!({ "songs": all.into_iter().map(|(t, _)| song(t)).collect::<Vec<_>>() })
}

// ---- Import --------------------------------------------------------------

struct FileSource(Mutex<Box<dyn ReadSeek>>, u64);
impl FileSource {
    fn new(mut f: Box<dyn ReadSeek>) -> std::io::Result<FileSource> {
        let n = std::io::Seek::seek(&mut f, std::io::SeekFrom::End(0))?;
        Ok(FileSource(Mutex::new(f), n))
    }
    fn at(&self, at: u64, len: usize) -> std::io::Result<Vec<u8>> {
        use std::io::{Seek, SeekFrom};
        let mut f = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f.seek(SeekFrom::Start(at))?;
        let mut out = Vec::with_capacity(len.min(1 << 20));
        std::io::Read::take(&mut *f, len as u64).read_to_end(&mut out)?;
        Ok(out)
    }
}
impl tags::Source for FileSource {
    fn size(&self) -> u64 { self.1 }
    fn read(&self, at: u64, len: usize) -> Option<Vec<u8>> { self.at(at, len).ok() }
}
impl RangeSource for FileSource {
    fn size(&self) -> u64 { self.1 }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let got = self.at(at, buf.len())?;
        buf[..got.len()].copy_from_slice(&got);
        Ok(got.len())
    }
}

pub(crate) fn is_audio(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO.contains(&e.to_ascii_lowercase().as_str()))
}

/// The audio files under what the person picked (folders walked, at most
/// `MOST_DEPTH` deep and `MOST_FILES` found, links not followed).
#[cfg(test)]
pub(crate) fn audio_files(picked: &[PathBuf]) -> Vec<Picked> { walk_audio(picked).0.into_iter().map(Picked::at).collect() }

/// The same, and what could not be read on the way (a folder, an entry of one,
/// a file's kind), each with why: Import says it, never skips it unsaid.
pub(crate) fn walk_audio(picked: &[PathBuf]) -> (Vec<PathBuf>, Vec<(String, String)>) {
    fn walk(p: &Path, depth: usize, out: &mut Vec<PathBuf>, unread: &mut Vec<(String, String)>) {
        if out.len() >= MOST_FILES { return; }
        let meta = match std::fs::symlink_metadata(p) {
            Ok(m) => m,
            Err(e) => { unread.push((p.display().to_string(), e.to_string())); return; }
        };
        if meta.is_dir() && depth < MOST_DEPTH {
            let rd = match std::fs::read_dir(p) {
                Ok(rd) => rd,
                Err(e) => { unread.push((p.display().to_string(), e.to_string())); return; }
            };
            let mut kids: Vec<PathBuf> = Vec::new();
            for e in rd {
                match e {
                    Ok(e) => kids.push(e.path()),
                    Err(e) => unread.push((p.display().to_string(), e.to_string())),
                }
            }
            kids.sort();
            for k in kids { walk(&k, depth + 1, out, unread); }
        } else if meta.is_file() && is_audio(p) {
            out.push(p.to_path_buf());
        }
    }
    let (mut out, mut unread) = (Vec::new(), Vec::new());
    for p in picked { walk(p, 0, &mut out, &mut unread); }
    (out, unread)
}

/// What Import did: the tracks added and each file it could not take, with why.
#[derive(Default, Debug)]
pub(crate) struct Imported {
    pub added: Vec<String>,
    /// how many were songs of the library already, to the byte: those are not added again
    pub there: usize,
    pub failed: Vec<(String, String)>,
}

/// Add each file to `lib`: tags and cover read, the original streamed in,
/// the small Opus copy made here when the library wants one.
#[cfg(test)]
pub(crate) fn import_files(lib: &RwLock<Music>, b: &dyn Blobs, files: &[Picked], now: i64, progress: &dyn Fn(usize)) -> Imported {
    import_by(lib, files, &|song| import_one(lib, b, song, now), progress)
}
fn import_by(lib: &RwLock<Music>, files: &[Picked], one: &dyn Fn(&Picked) -> Result<Option<String>, String>, progress: &dyn Fn(usize)) -> Imported {
    let mut out = Imported::default();
    // a big folder writes this device's state every so often, not after each song
    let held = || lib.read().unwrap_or_else(|e| e.into_inner());
    held().hold_saves();
    for (i, song) in files.iter().enumerate() {
        progress(i);
        match one(song) {
            Ok(Some(id)) => out.added.push(id),
            Ok(None) => out.there += 1,
            Err(e) => out.failed.push((song.name.clone(), e)),
        }
    }
    if let Err(e) = held().release_saves() { out.failed.push(("this device's list of songs".into(), e)); }
    out
}

/// One of them: the id of the song it became; none where it is one already
pub(crate) fn import_one(lib: &RwLock<Music>, b: &dyn Blobs, song: &Picked, now: i64) -> Result<Option<String>, String> {
    let Some(added) = store_one(lib, b, song, now)? else { return Ok(None) };
    lib.write().unwrap_or_else(|e| e.into_inner()).added(added).map(Some)
}

/// Its bytes and its entry stored, not yet in this device's view of the library; none, and nothing
/// stored, where these very bytes are a song of it that is not in Trash
pub(crate) fn store_one(lib: &RwLock<Music>, b: &dyn Blobs, song: &Picked, now: i64) -> Result<Option<commonty_music_store::Added>, String> {
    let held = || lib.read().unwrap_or_else(|e| e.into_inner());
    let mut adder = held().adder(b)?;
    let print = song.open().and_then(|mut f| adder.print(&mut f)).map_err(|e| e.to_string())?;
    if held().holds(&print).is_some() { return Ok(None); }
    let source = || song.open_parts().and_then(FileSource::new).map_err(|e| e.to_string());
    let src = source()?;
    let mut read = tags::read(&src).map_err(|e| match e { tags::Error::Unknown => "not a song file we play".to_string(), tags::Error::Broken => "a damaged file".to_string() })?;
    read.tags.fill_from_name(&song.name);
    let want = Track::from_read("import", "0000000000000000", src.1, &read, now);
    let small = if held().library_settings().small_copies && want.wants_small() {
        let mut bytes = Vec::new();
        let made = commonty_music_play::encode_small(&want, Arc::new(source()?), &mut bytes);
        // a file the player cannot decode is still kept, as it came
        made.ok().map(|_| bytes)
    } else { None };
    // how loud it is, where its tags do not say; a file the player cannot decode plays as it came
    if read.tags.rg_track_gain.is_none() && read.tags.rg_album_gain.is_none() {
        adder.loud = commonty_music_play::loudness::measure(&want, Arc::new(source()?)).ok().flatten();
    }
    let open = || -> std::io::Result<Box<dyn Read>> { Ok(Box::new(song.open()?)) };
    let small_open = small.map(|bytes| move || -> std::io::Result<Box<dyn Read>> { Ok(Box::new(Cursor::new(bytes.clone()))) });
    // stored with the library free: the screens and the player go on
    adder.store(b, &open, &read, Tags::default(), small_open.as_ref().map(|f| f as &dyn Fn() -> std::io::Result<Box<dyn Read>>), now, &|fp| held().holds(fp)).map(Some)
}

/// Import, behind the screen: the files that could not be looked at are named with those that did not go in
fn import(device: &Device, files: Vec<Picked>, unread: Vec<(String, String)>, space: &str) -> Result<Value, String> {
    let o = opened_in(device, space)?;
    let space = space.to_string();
    let sitting = device.this_sitting().ok_or("Commonty is locked")?;
    let total = files.len();
    let was_running = sitting.memory(|st: &mut Importing| {
        let was = st.running;
        if !was { *st = Importing { running: true, total, ..Default::default() }; }
        was
    }).ok_or("Commonty is locked")?;
    if was_running { return Err("Import is running already".into()); }
    let began = device.behind("music", move |s| {
        let store = Store(s.device());
        let progress = |i: usize| { s.memory(|st: &mut Importing| st.done = i); };
        let one = |song: &Picked| if space == ME { import_one(&o.lib, &store, song, now() as i64) } else { crate::music_family::add(s.device(), &space, &o.lib, song, now() as i64) };
        let done = import_by(&o.lib, &files, &one, &progress);
        let failed = unread.into_iter().chain(done.failed).collect();
        s.memory(|st: &mut Importing| *st = Importing { running: false, done: total, total, added: done.added.len(), there: done.there, failed });
    });
    if !began {
        sitting.memory(|st: &mut Importing| *st = Importing::default());
        return Err("Commonty is locked".into());
    }
    Ok(device.music_import_state())
}

/// Where Import has got to, in the sitting's memory: a lock drops it
#[derive(Default, Clone)]
struct Importing { running: bool, done: usize, total: usize, added: usize, there: usize, failed: Vec<(String, String)> }
impl commonty_app_device::sitting::OfSitting for Importing {
    const APP: &'static str = "music";
}

// ---- the library on this device ------------------------------------------

fn fingerprint_key(c: &commonty_storage::client::Client) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
    let gen0 = c.ring().gen(0).map_err(|e| e.to_string())?;
    Ok(zeroize::Zeroizing::new(blake3::derive_key("commonty music fingerprint v1", &gen0.data)))
}

/// The person's own library.
pub(crate) fn opened(device: &Device) -> Result<Opened, String> { opened_in(device, ME) }

/// The library of a space, from this device's copy.
pub(crate) fn opened_in(device: &Device, space: &str) -> Result<Opened, String> {
    let at = (device.dir.clone(), space.to_string());
    if let Some(o) = open().lock().unwrap_or_else(|e| e.into_inner()).get(&at) { return Ok(o.clone()); }
    if space != ME && !commonty_app_core::org::key_ok(space) { return Err("not a space".into()); }
    let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(o) = open().lock().unwrap_or_else(|e| e.into_inner()).get(&at) { return Ok(o.clone()); }
    let dir = device.dir.join("music");
    let (device_key, fp) = device.with_client(|c| Ok((c.device_key(), fingerprint_key(c)?)))?;
    let key = cache_key(&dir, device_key.as_ref())?;
    // the index and covers sealed under this device's key; downloads and the cache under a second
    let index_key = blake3::derive_key("commonty music index v1", &*key);
    let lib = if space == ME { Music::open(&dir.join("cache"), index_key, *key, *fp, ME, Whose::Personal(ME.into()), ME)? } else {
        // a file has one name for everybody in the family, whoever adds it; what is kept here is under this device's keys
        let fp = blake3::derive_key("commonty music family fingerprint v1", space.as_bytes());
        let of = |k: &[u8; 32]| *blake3::keyed_hash(k, space.as_bytes()).as_bytes();
        let me = hex::encode(device.account_key()?);
        let mut m = Music::open(&dir.join("s").join(space), of(&index_key), of(&key), fp, space, Whose::Shared(space.into()), &me)?;
        crate::music_family::waiting_in(device, space, &mut m);
        m
    };
    let token = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    let o = Opened { lib: Arc::new(RwLock::new(lib)), token };
    open().lock().unwrap_or_else(|e| e.into_inner()).insert(at, o.clone());
    Ok(o)
}

/// What reads a library's bytes from storage.
fn reader<'d>(device: &'d Device, space: &'d str) -> Box<dyn Blobs + 'd> {
    if space == ME { Box::new(Store(device)) } else { Box::new(crate::music_family::Lazy { d: device, space }) }
}

/// What was read of storage so far for one reading of a library, and what it lacks: asked for after, with the library free
#[derive(Default)]
struct Ahead { had: BTreeMap<Part, Result<Vec<u8>, String>>, lacks: Mutex<Option<Part>> }
type Part = (String, Option<(u64, u64)>);
impl Ahead {
    fn give(&self, p: Part) -> Result<Vec<u8>, String> {
        if let Some(had) = self.had.get(&p) { return had.clone(); }
        *self.lacks.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
        Err("not read yet".into())
    }
}
impl Blobs for Ahead {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.give((name.into(), None)) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> { self.give((name.into(), Some((offset, len)))) }
    fn put(&self, _: &str, _: &[u8]) -> Result<(), String> { Err("not written from here".into()) }
    fn delete(&self, _: &str) -> Result<(), String> { Err("not written from here".into()) }
    fn list(&self, _: &str) -> Result<Vec<(String, String)>, String> { Err("not listed here".into()) }
    fn age(&self) -> Option<i64> { Some(0) }
}
/// A song's bytes or a cover read by `f`. The library is not held while a box is waited for: a press that
/// changes it meanwhile waits for nothing.
pub(crate) fn read_free<T>(lib: &RwLock<Music>, b: &dyn Blobs, f: impl Fn(&Music, &dyn Blobs) -> Result<T, String>) -> Result<T, String> {
    let mut ahead = Ahead::default();
    loop {
        let out = f(&lib.read().unwrap_or_else(|e| e.into_inner()), &ahead);
        let Some(p) = ahead.lacks.lock().unwrap_or_else(|e| e.into_inner()).take() else { return out };
        let got = match p.1 { Some((offset, len)) => b.get_range(&p.0, offset, len), None => b.get(&p.0) };
        ahead.had.insert(p, got);
    }
}

/// A song of any library as the window draws it, from this device's copy.
fn words_of(device: &Device, r: &TrackRef) -> Option<Value> {
    let o = opened_in(device, &r.space).ok()?;
    let lib = o.lib.read().unwrap_or_else(|e| e.into_inner());
    lib.track(&r.id).map(song)
}

/// Which of these songs are a family's: those not in the person's own library, looked for in the
/// one shown and in those opened since the unlock.
fn shared_of(device: &Device, own: &RwLock<Music>, ids: &[&str]) -> Families {
    let mine = |id: &str| own.read().unwrap_or_else(|e| e.into_inner()).track(id).is_some();
    let all: Vec<(String, Arc<RwLock<Music>>)> = open().lock().unwrap_or_else(|e| e.into_inner()).iter()
        .filter(|((dir, space), _)| *dir == device.dir && space != ME).map(|((_, space), o)| (space.clone(), o.lib.clone())).collect();
    ids.iter().filter(|id| free_parts(id).is_none() && !mine(id)).filter_map(|id| {
        all.iter().find(|(_, l)| l.read().unwrap_or_else(|e| e.into_inner()).track(id).is_some()).map(|(space, _)| (id.to_string(), space.clone()))
    }).collect()
}
/// The songs an action names.
fn named(action: &Value) -> Vec<&str> { action["tracks"].as_array().into_iter().flatten().chain([&action["track"], &action["song"]]).filter_map(Value::as_str).collect() }

/// The catalogues as this sitting holds them: a lock lets them go, with their key.
#[derive(Default)]
struct Shelved(Option<Arc<crate::catalogue::shelf::Shelf>>);
impl commonty_app_device::sitting::OfSitting for Shelved {
    const APP: &'static str = "music";
}
fn shelf(device: &Device, sitting: &commonty_app_device::sitting::Sitting) -> Result<Arc<crate::catalogue::shelf::Shelf>, String> {
    use crate::catalogue::{keep::Keep, shelf::Shelf, sources, Https};
    if let Some(s) = sitting.memory(|s: &mut Shelved| s.0.clone()).ok_or("Commonty is locked")? { return Ok(s); }
    let dir = device.dir.join("music");
    let device_key = device.with_client(|c| Ok(c.device_key()))?;
    let key = blake3::derive_key("commonty music catalogue v1", &*cache_key(&dir, device_key.as_ref())?);
    let made = Arc::new(Shelf::new(Keep::new(dir.join("catalogue"), key), sources(), Box::new(Https::default()), Box::new(|| now() as u64)));
    // two asked at once: both get the one that is kept
    sitting.memory(|s: &mut Shelved| s.0.get_or_insert(made).clone()).ok_or_else(|| "Commonty is locked".into())
}

/// The radio or the mix that plays (docs/design/music.md, Radio and the mix): its queue's token and
/// what is still to come.
struct Radio { of: commonty_music_play::Alive, lib: Arc<RwLock<Music>>, pool: Mutex<crate::catalogue::mix::Pool>, down: Mutex<Option<std::time::Instant>> }
#[derive(Default)]
struct Going(Option<Arc<Radio>>);
impl commonty_app_device::sitting::OfSitting for Going {
    const APP: &'static str = "music";
}
/// Files are being stored again: one at a time on this device.
static STORING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Store again what a freeing took and a song still names, with the library free for the screens.
fn store_lost(lib: &RwLock<Music>, b: &dyn Blobs) {
    let lost = lib.read().unwrap_or_else(|e| e.into_inner()).lost_files();
    for f in lost {
        // tried again at the next look; until then the song is not shown
        if let Err(e) = f.store(b).and_then(|_| lib.write().unwrap_or_else(|e| e.into_inner()).found(b, &f)) { eprintln!("music: a file is stored again later: {e}"); }
    }
}

/// Where the queue that plays was started from, as the page named it.
#[derive(Default)]
struct PlayingFrom(Option<(commonty_music_play::Alive, Value)>);
impl commonty_app_device::sitting::OfSitting for PlayingFrom {
    const APP: &'static str = "music";
}
const FROM_MOST: usize = 2048;
/// Keep `from` with the queue just started, whose status is `v`; not with one
/// that another press has started since: that one has its own.
fn started_from(p: &Player, sitting: &commonty_app_device::sitting::Sitting, from: &Value, v: &mut Value) {
    if !from.is_object() || from.to_string().len() > FROM_MOST || p.status().track.is_none_or(|t| v["track"] != t.id) { return; }
    sitting.memory(|f: &mut PlayingFrom| f.0 = Some((p.alive(), from.clone())));
    v["from"] = from.clone();
}
/// Songs are added when fewer than this are left, this many at a time
const RADIO_LEFT: usize = 3;
const RADIO_MORE: usize = 5;
/// How many of the songs that follow have their start asked for ahead: Next pressed again and again
const NEXT_AHEAD: usize = 3;
/// A source that is down is asked again after this
const RADIO_REST: std::time::Duration = std::time::Duration::from_secs(60);

/// Songs of the pool as the queue holds them, and whether the sources answered
fn radio_next(n: usize, pool: &mut crate::catalogue::mix::Pool, shelf: &crate::catalogue::shelf::Shelf, lib: &RwLock<Music>, sitting: &commonty_app_device::sitting::Sitting) -> (Vec<(TrackRef, Option<crate::catalogue::Found>)>, bool) {
    use crate::catalogue::mix::Next;
    let (songs, up) = pool.next(n, &|id| lib.read().unwrap_or_else(|e| e.into_inner()).tracks().any(|t| t.id == id), &|f| if sitting.now() { shelf.streams(&f.source, &f.id) } else { Err("locked".into()) });
    let refs = songs.into_iter().filter_map(|s| match s {
        Next::Own(id) => Some((TrackRef::new(lib.read().unwrap_or_else(|e| e.into_inner()).space(), &id), None)),
        // one that cannot be read is left out
        Next::Far(page, song, stream) => Some((crate::catalogue::ready(&page, &[(song, stream)], None, sitting).ok()?.0.pop()?, Some(page.found))),
    }).collect();
    (refs, up)
}

/// A few more songs behind the radio's last ones, while it plays: the first as soon as it is
/// found, for a press on Next. One at a time; one that is no
/// longer the player's queue is given nothing.
fn radio_on(device: &Device, radio: Arc<Radio>, shelf: Arc<crate::catalogue::shelf::Shelf>, lib: Arc<RwLock<Music>>, backend: Arc<dyn Backend>, p: Arc<Player>) {
    let _ = device.behind("music", move |s| { // no thread: the next look asks again
        let Ok(mut pool) = radio.pool.try_lock() else { return };
        let mut added = false;
        for n in [1, RADIO_MORE - 1] {
            let (refs, up) = radio_next(n, &mut pool, &shelf, &lib, s);
            // down, or all played: not looked at every second
            let none = !up || refs.is_empty();
            if none { *radio.down.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now()); }
            let refs: Vec<TrackRef> = refs.into_iter().map(|r| r.0).collect();
            let Ok(more) = LockedQueue::build(&Maker { lib: lib.clone(), backend: backend.clone(), offline_only: false, ready: Some(s.clone()) }, &refs) else { break };
            added |= p.add(&radio.of, more) == Ok(true);
            if none || !radio.of.is() { break; }
        }
        if added && lib.read().unwrap_or_else(|e| e.into_inner()).space() == ME {
            let own = p.snapshot().queue.into_iter().filter(|r| r.space == ME).map(|r| r.id).collect();
            keep_queue(s.device(), lib, own);
        }
    });
}

fn word<'a>(action: &'a Value, field: &str) -> Result<&'a str, String> { action[field].as_str().ok_or_else(|| format!("no {field}")) }

/// Every name of the person's own library, for the suggestions.
fn own_names(m: &Music, own: &Music) -> Vec<crate::catalogue::suggest::Name> {
    use crate::catalogue::suggest::Name;
    let name = |kind, id: &str, text: &str, by: &str, art: &Option<String>, weight| Name { kind, source: String::new(), id: id.into(), text: text.into(), by: by.into(), art: art.as_ref().map(|a| format!("mu/{a}")), weight };
    let mut all: Vec<Name> = m.tracks().map(|t| { let (title, by, _) = text_of(&t.tags()); name("song", &t.id, &title, &by, &t.art, 30) }).collect();
    let g = m.grouped();
    all.extend(g.albums.values().map(|a| name("album", &a.key.id(), &a.title, &a.artist, &a.art, 32)));
    all.extend(g.artists.values().map(|a| name("artist", &a.key, &a.name, "", &None, 34)));
    all.extend(own.saved().active().into_iter().map(|r| Name { kind: "album", source: r.source.clone(), id: r.id.clone(), text: r.title.clone(), by: r.by.clone(), art: r.cover.then(|| format!("mr/{}/{}", r.source, r.id)), weight: 31 }));
    all.extend(own.playlists().map(|p| name("playlist", &p.id, &p.name, "", &None, 34)));
    all
}
/// A number that changes when a name in the library does, or another library is shown.
fn names_stamp(m: &Music, own: &Music) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    m.space().hash(&mut h);
    for t in m.tracks() {
        t.id.hash(&mut h);
        for g in [&t.edited, &t.read] { (&g.title, &g.artists, &g.album, &g.album_artists).hash(&mut h); }
        t.art.hash(&mut h);
    }
    for p in own.playlists() { (&p.id, &p.name).hash(&mut h); }
    for r in own.saved().active() { (&r.source, &r.id).hash(&mut h); }
    h.finish()
}

fn nobody(_: &str, _: u64) -> Standing { Standing { role: None, rung: None, rights: Default::default() } }

/// What Music adds to the device: the window's `music` command, Import
/// from the file dialog's picks, and the covers the `photo:` scheme serves
pub trait MusicExt {
    fn music_unlocked(&self) -> Result<(), String>;
    fn music(&self, app: &tauri::AppHandle, action: &Value, pin: &Option<zeroize::Zeroizing<String>>) -> Result<Value, String>;
    fn music_does(&self, app: &tauri::AppHandle, action: &Value, pin: &Option<zeroize::Zeroizing<String>>) -> Result<Value, String>;
    fn music_import_picked(&self, picked: Vec<PathBuf>, action: &Value) -> Result<Value, String>;
    #[cfg(target_os = "android")]
    fn music_import_files(&self, picked: Vec<Picked>, action: &Value) -> Result<Value, String>;
    /// What of `music` needs no window and no sound: the library as it is
    /// shown, brought up to date, its Trash, and a playlist kept
    fn music_library(&self, action: &Value) -> Result<Value, String>;
    fn music_import_state(&self) -> Value;
    fn music_folders_add(&self, folders: Vec<PathBuf>) -> Result<Value, String>;
    fn music_folders_look(&self);
    fn music_art(&self, path: &str) -> Result<Vec<u8>, String>;
}

// ---- this device's storage, as the library reads and writes it -----------

pub(crate) struct Store<'a>(pub(crate) &'a Device);
impl Store<'_> {
    fn saves(&self) -> commonty_app_device::saves::Saves { self.0.saves("music") }
}
impl Blobs for Store<'_> {
    // read with no client held while the boxes answer (plans.rs)
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.saves().range(name, 0, u64::MAX) }
    // by core's saves, kept there while a sync has the storage; a larger one
    // they do not take waits for it
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        commonty_app_device::plans::changed(&self.0.dir, name);
        match self.saves().write(name, bytes) {
            Err(_) if bytes.len() > commonty_app_device::reads::SAVE_FILE_MAX => {}
            done => return done,
        }
        self.0.with_client_mut_bg(|c| c.put(name, bytes).map(|_| ()).map_err(|e| e.to_string()))
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.saves().delete(name)
    }
    // on this device's disk when it returns, a sync under way or not
    fn update(&self, name: &str, join: commonty_storage::merged::Join, change: &mut commonty_storage::merged::Change) -> Result<Option<Vec<u8>>, String> {
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.saves().update_joined(name, join, change)
    }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        // the app's own names only: any other file under music/ is the person's,
        // and is never read, joined or freed as Music's
        let mut all = self.0.with_client(|c| Ok(c.list_under(prefix).into_iter().filter(|l| own_file(&l.name))
            .map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect()))?;
        self.saves().overlay(prefix, &mut all)?;
        Ok(all)
    }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        commonty_app_device::plans::changed(&self.0.dir, name);
        // its own header says how large it is, for the room it needs here
        let (size, mut r) = commonty_music_store::sized(r).map_err(|e| e.to_string())?;
        self.saves().add_file(name, size, &mut r).map(drop)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> { self.saves().range(name, offset, len) }
    // asked only before something is freed: never by a person's own change
    fn age(&self) -> Option<i64> { self.0.view_age().map(|a| a as i64) }
}

// this device's Music cache key, sealed to its device key: made the first time
fn cache_key(dir: &Path, device_key: &dyn commonty_storage::keys::DeviceKey) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    Ok(zeroize::Zeroizing::new(match std::fs::read(dir.join("key.sealed")) {
        Ok(b) => {
            let open = zeroize::Zeroizing::new(device_key.unseal(&b).map_err(|e| e.to_string())?);
            open.as_slice().try_into().map_err(|_| "a damaged music key")?
        }
        Err(_) => {
            let k: [u8; 32] = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
            let s = commonty_storage::keys::seal_to(&device_key.seal_public(), &k).map_err(|e| e.to_string())?;
            commonty_storage::boxes::atomic_write(dir, "key.sealed", &s, None).map_err(|e| e.to_string())?;
            k
        }
    }))
}

impl MusicExt for Device {
    fn music_unlocked(&self) -> Result<(), String> { self.with_client(|_| Ok(())) }

    /// What the window asks of Music. What starts a queue says where it is
    /// from (`from`: the page's own words and view); it is kept with that queue.
    fn music(&self, app: &tauri::AppHandle, action: &Value, pin: &Option<zeroize::Zeroizing<String>>) -> Result<Value, String> {
        let mut v = self.music_does(app, action, pin)?;
        // what these change may be kept on this device: it is looked at with the change in
        if matches!(action["do"].as_str(), Some("playlist" | "remove" | "restore" | "emptyTrash" | "refresh")) { self.here_soon(); }
        let player = player_slot().lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let (Some(p), Some(sitting)) = (player, self.this_sitting()) { started_from(&p, &sitting, &action["from"], &mut v); }
        Ok(v)
    }

    /// Never waits for a client out on the
    /// network: the library's first screen is this device's copy.
    fn music_does(&self, app: &tauri::AppHandle, action: &Value, pin: &Option<zeroize::Zeroizing<String>>) -> Result<Value, String> {
        let pressed = std::time::Instant::now();
        self.unlocked_here()?;
        let o = opened(self)?;
        // for Files: every song by a name a person reads, and the album it opens in
        if action["do"] == "named" {
            let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
            return Ok(json!(crate::music_named::named(m.tracks()).into_iter().map(|(name, t)| json!({ "id": t.id, "name": name, "size": t.size, "time": t.added,
                "album": commonty_music_core::group::album_key(&t.tags()).map(|k| k.id()) })).collect::<Vec<_>>()));
        }
        // the library shown: the person's own, or a family's
        let space = space_of(action)?;
        let l = opened_in(self, &space)?;
        let shared = shared_of(self, &o.lib, &named(action));
        // the library a song is in, whichever is shown
        let of = |id: &str| shared.get(id).map_or_else(|| Ok(o.clone()), |s| opened_in(self, s));
        // a change of the library a song is in
        let change = |id: &str, f: &dyn Fn(&mut Music, &dyn Blobs) -> Result<(), String>| -> Result<Value, String> {
            let lib = of(id)?.lib;
            match shared.get(id) {
                Some(s) => crate::music_family::change(self, s, &lib, |m, b| f(m, b))?,
                None => f(&mut lib.write().unwrap_or_else(|e| e.into_inner()), &Store(self))?,
            }
            Ok(json!({ "ok": true }))
        };
        // the library shown, and what may be done in it, from this device's copy
        let shown = |rights: Value| -> Value {
            let own = o.lib.read().unwrap_or_else(|e| e.into_inner()).playlists().flat_map(|p| p.tracks.clone()).collect::<BTreeSet<_>>();
            let far: BTreeMap<TrackRef, Value> = own.into_iter().filter(|t| t.space != ME && t.space != FREE && t.space != space).filter_map(|t| Some((t.clone(), words_of(self, &t)?))).collect();
            let other = |t: &TrackRef| far.get(t).cloned();
            let mut v = if space == ME {
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                shown_json(&m, &m, &other, &o.token)
            } else { shown_json(&l.lib.read().unwrap_or_else(|e| e.into_inner()), &o.lib.read().unwrap_or_else(|e| e.into_inner()), &other, &l.token) };
            v["space"] = rights;
            v["notSent"] = crate::music_family::not_sent(self);
            v["import"] = self.music_import_state();
            v
        };
        let sitting = self.this_sitting().ok_or("Commonty is locked")?;
        // unlocked again: the player takes every control, the open library the proof
        let locked = player_slot().lock().unwrap_or_else(|e| e.into_inner()).clone().filter(|p| p.status().locked);
        if let Some(p) = locked {
            p.unlock(&Maker { lib: o.lib.clone(), backend: Arc::new(NoStorage), offline_only: true, ready: None });
            crate::music_podcast::back(&sitting, &p);
            crate::music_history::place_now(self, o.lib.clone(), &sitting, &p);
        }
        // a Subsonic server the person turned on runs, and reads the open library
        crate::music_server::resume(self, app, &o);
        let backend = || -> Arc<dyn Backend> { Arc::new(DeviceBackend { app: app.clone(), lib: o.lib.clone(), space: ME.into() }) };
        // the kept queue, once a sitting, into a player with none of its own
        restore_queue(self, &sitting, &o.lib, backend(), &|| player(self), &|| {});
        // a record still opening does not take over from what is pressed after it
        // (nor one of these from what is pressed after it)
        let press = matches!(action["do"].as_str(), Some("archivePlay" | "podcastPlay" | "serverPlay")).then(|| shelf(self, &sitting).ok()).flatten().map(|s| { let n = s.press(); (s, n) });
        let play_ready = |refs: &[TrackRef], at: usize| -> Result<Arc<Player>, String> {
            let queue = LockedQueue::build(&Maker { lib: o.lib.clone(), backend: backend(), offline_only: false, ready: Some(sitting.clone()) }, refs).map_err(|e| e.to_string())?;
            let p = player(self)?;
            if press.as_ref().is_some_and(|(s, n)| !s.still_pressed(*n)) { return Err("something else was chosen since".into()); }
            crate::music_podcast::Ready::pressed(&sitting, refs.get(at).map_or("", |r| &r.id));
            p.set_queue_since(queue, at, pressed).map_err(refused)?;
            Ok(p)
        };
        let out = match action["do"].as_str() {
            Some("open") => {
                // the sound output is opened now, behind the page, so the first press does not wait for it
                self.behind("music", |s| { let _ = player(s.device()); });
                let mut v = shown(crate::music_family::rights_held(self, &space));
                v["player"] = player_slot().lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(Value::Null, |p| status_json(p, Some(&sitting)));
                Ok(v)
            }
            // behind the first screen: what other devices added
            Some("refresh") if space != ME => {
                let rights = crate::music_family::rights(self, &space)?;
                // one nobody has added to yet has nothing to read
                if rights["ready"] == true && rights["read"] == true { crate::music_family::refresh(self, &space, &l.lib)?; }
                Ok(json!({ "ok": true }))
            }
            // what did not go to the family, seen
            Some("notSentSeen") => crate::music_family::seen(self).map(|()| json!({ "ok": true })),
            // a family's library made ready, by someone who may add to it
            Some("setUp") => {
                crate::music_family::start(self, &space)?;
                Ok(shown(crate::music_family::rights(self, &space)?))
            }
            Some("refresh" | "playlistSave") => self.music_library(action),
            Some("status") => {
                look_at_network(self);
                let player = player_slot().lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(p) = &player {
                    crate::music_times::note(&self.dir, p);
                    crate::music_history::note(self, o.lib.clone(), shelf(self, &sitting)?, &sitting, p);
                    // the radio goes on: more songs before the last has begun
                    if let Some(r) = sitting.memory(|r: &mut Going| r.0.clone()).flatten().filter(|r| r.of.is()) {
                        let snap = p.snapshot();
                        let rests = r.down.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < RADIO_REST);
                        if snap.playing && !rests && snap.at + RADIO_LEFT >= snap.order.len() { { let lib = r.lib.clone(); radio_on(self, r, shelf(self, &sitting)?, lib, backend(), p.clone()); } }
                    }
                }
                Ok(player.map_or(Value::Null, |p| status_json(&p, Some(&sitting))))
            }
            Some("play") => {
                let ids: Vec<&str> = action["tracks"].as_array().ok_or("no tracks")?.iter().filter_map(Value::as_str).collect();
                let start = action["start"].as_u64().unwrap_or(0) as usize;
                let shelf = shelf(self, &sitting)?;
                let press = shelf.press();
                let (refs, record) = to_play(&ids, start, &o.lib, &shared, &shelf, &sitting)?;
                let queue = LockedQueue::build(&Maker { lib: o.lib.clone(), backend: backend(), offline_only: false, ready: Some(sitting.clone()) }, &refs).map_err(|e| e.to_string())?;
                let p = player(self)?;
                if !shelf.still_pressed(press) { return Err("something else was chosen since".into()); }
                crate::music_podcast::Ready::pressed(&sitting, refs.get(start).map_or("", |r| &r.id));
                p.set_queue_since(queue, start, pressed).map_err(refused)?;
                keep_queue(self, o.lib.clone(), refs.into_iter().filter(|r| r.space == ME).map(|r| r.id).collect());
                if let Some(f) = &record { let _ = shelf.has_played(f); }
                // for the mix; one that cannot be written does not stop the song
                if let Some(id) = ids.get(start).filter(|id| free_parts(id).is_none() && !shared.contains_key(**id) && !o.lib.read().unwrap_or_else(|e| e.into_inner()).settings().history_paused) { let _ = shelf.own_played(id); }
                Ok(status_json(&p, Some(&sitting)))
            }
            // songs into the queue, after the one that plays (`next`) or after the last: `tracks`, or the
            // record `id` of `source`. With no queue they are one, and play
            Some("enqueue") => {
                let shelf = shelf(self, &sitting)?;
                let refs = if action["id"].is_string() {
                    let (page, songs) = shelf.streams(word(action, "source")?, word(action, "id")?)?;
                    crate::catalogue::ready(&page, &songs, None, &sitting)?.0
                } else {
                    let ids: Vec<&str> = action["tracks"].as_array().ok_or("no tracks")?.iter().filter_map(Value::as_str).collect();
                    to_play(&ids, 0, &o.lib, &shared, &shelf, &sitting)?.0
                };
                let queue = LockedQueue::build(&Maker { lib: o.lib.clone(), backend: backend(), offline_only: false, ready: Some(sitting.clone()) }, &refs).map_err(|e| e.to_string())?;
                let p = player(self)?;
                if p.snapshot().queue.is_empty() { p.set_queue_since(queue, 0, pressed) } else { p.insert(queue, action["next"] == true) }.map_err(refused)?;
                keep_queue(self, o.lib.clone(), p.snapshot().queue.into_iter().filter(|r| r.space == ME).map(|r| r.id).collect());
                Ok(status_json(&p, Some(&sitting)))
            }
            // opens no output: the page says it before anything plays
            Some("control") if action["op"] == "volume" => {
                let to = action["to"].as_u64().ok_or("no volume")?.min(100) as u8;
                VOLUME.store(to, std::sync::atomic::Ordering::Relaxed);
                if let Some(p) = player_slot().lock().unwrap_or_else(|e| e.into_inner()).as_ref() { p.set_volume(loudness(to)); }
                Ok(json!({ "ok": true }))
            }
            Some("control") => {
                let p = player(self)?;
                match action["op"].as_str() {
                    Some("play") => p.play(),
                    Some("pause") => { p.pause(); Ok(()) }
                    Some("toggle") => p.toggle(),
                    Some("next") => p.next(),
                    Some("previous") => p.previous(),
                    // to a place in the queue, whatever its songs are from
                    Some("jump") => p.play_item(action["at"].as_u64().ok_or("no place")? as usize),
                    // `at`: the place in the play order the person saw song `track` at. Gone meanwhile: nothing to do
                    Some(op @ ("take" | "move")) => {
                        let at = action["at"].as_u64().ok_or("no place")? as usize;
                        match p.snapshot().queue.iter().find(|r| Some(r.id.as_str()) == action["track"].as_str()) {
                            None => Ok(()),
                            Some(r) if op == "take" => p.take_out(at, r),
                            Some(r) => p.move_to(at, action["to"].as_u64().ok_or("no place")? as usize, r),
                        }
                    }
                    Some("seek") => p.seek(action["ms"].as_u64().unwrap_or(0)),
                    // after some minutes, at the end of the song or of the album, or not
                    Some("sleep") => match (action["minutes"].as_u64(), action["at"].as_str()) {
                        (Some(m), _) => p.sleep_in(m.clamp(1, 24 * 60) * 60_000),
                        (_, Some("song")) => p.set_sleep(Sleep::Song),
                        (_, Some("album")) => p.set_sleep(Sleep::Album),
                        _ => p.set_sleep(Sleep::Off),
                    },
                    Some("shuffle") => p.set_shuffle(action["on"].as_bool().unwrap_or(false)),
                    Some("repeat") => p.set_repeat(match action["mode"].as_str() { Some("all") => Repeat::All, Some("one") => Repeat::One, _ => Repeat::Off }),
                    _ => return Err("no such control".into()),
                }.map_err(refused)?;
                Ok(status_json(&p, Some(&sitting)))
            }
            Some("remove") => {
                let id = action["track"].as_str().ok_or("no track")?;
                change(id, &|m, b| m.remove(b, id, now() as i64))
            }
            Some("restore") => {
                let id = action["track"].as_str().ok_or("no track")?;
                change(id, &|m, b| m.restore(b, id))
            }
            // what the person saw in Trash and said yes to, and nothing that came there since
            Some("emptyTrash") => {
                let store = Store(self);
                let ids: Vec<String> = action["tracks"].as_array().ok_or("no songs")?.iter().filter_map(|t| t.as_str().map(String::from)).collect();
                let gone = if space == ME { o.lib.write().unwrap_or_else(|e| e.into_inner()).empty_trash(&store, &ids, now() as i64)? }
                    else { crate::music_family::change(self, &space, &l.lib, |m, b| m.empty_trash(b, &ids, now() as i64))? };
                Ok(json!({ "gone": gone }))
            }
            Some("trash") => Ok(trash_json(&l.lib.read().unwrap_or_else(|e| e.into_inner()))),
            Some("sound") => {
                let p = player_slot().lock().unwrap_or_else(|e| e.into_inner()).clone();
                crate::music_sound::sound(self, action, p)
            }
            // the library's own settings (the small copies Import makes) and what it holds
            Some("prefs") => {
                if let Some(on) = action["smallCopies"].as_bool() {
                    let store = Store(self);
                    let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                    let mut s = m.library_settings();
                    s.small_copies = on;
                    m.set_library_settings(&store, s)?;
                }
                if let Some(on) = action["originalOnData"].as_bool() {
                    let store = Store(self);
                    o.lib.write().unwrap_or_else(|e| e.into_inner()).change_settings(&Mine(&store), now() as i64, &|s| s.original_on_data = on)?;
                    sitting.memory(|n: &mut NetworkNow| n.original_on_data = on);
                    plays_as_known(self);
                }
                if let Some(on) = action["lookups"].as_bool() {
                    let store = Store(self);
                    let mine = Mine(&store);
                    let mut m = o.lib.write().unwrap_or_else(|e| e.into_inner());
                    m.change_settings(&mine, now() as i64, &|s| s.lookups = on)?;
                }
                if let Some(on) = action["covers"].as_bool() {
                    let store = Store(self);
                    o.lib.write().unwrap_or_else(|e| e.into_inner()).choose_covers(&Mine(&store), on, now() as i64)?;
                }
                if let Some(on) = action["history"].as_bool() {
                    let store = Store(self);
                    o.lib.write().unwrap_or_else(|e| e.into_inner()).change_settings(&Mine(&store), now() as i64, &|s| s.history_paused = !on)?;
                }
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                Ok(json!({ "history": !m.settings().history_paused, "smallCopies": m.library_settings().small_copies, "lookups": m.settings().looks_up(), "covers": m.covers_chosen(), "originalOnData": m.settings().original_on_data, "folders": cfg!(not(target_os = "android")), "songs": m.tracks().count(), "trash": m.trash().len() }))
            }
            Some("lyrics") => {
                let id = action["track"].as_str().ok_or("no track")?;
                let of = of(id)?;
                let lib = of.lib.read().unwrap_or_else(|e| e.into_inner());
                Ok(lib.lyrics(id).map_or(json!({ "plain": null, "synced": [] }), |l| json!({ "plain": l.plain, "synced": l.synced })))
            }
            // lyrics and covers from outside, when the person has look-ups on
            Some("lookup") => Ok(crate::music_lookup::start(self, o.lib.clone(), action["retry"].as_bool().unwrap_or(false))),
            Some("lookupState") => Ok(crate::music_lookup::state(self)),
            // a playlist from a file or pasted text: each line matched to a song of this library, for the person to look over
            Some("playlistRead") => read_playlist(&l.lib.read().unwrap_or_else(|e| e.into_inner()), action["text"].as_str().ok_or("no text")?),
            Some("playlist") => {
                let store = Store(self);
                let free = free_songs(&action["tracks"], &o.lib, &*shelf(self, &sitting)?, now() as i64)?;
                o.lib.write().unwrap_or_else(|e| e.into_inner()).keep_free(&Mine(&store), free)?;
                change_playlists(&mut o.lib.write().unwrap_or_else(|e| e.into_inner()), &Mine(&store), action, &shared, now() as i64)
            }
            // what the person listened to, with `from <= at < until` in seconds, and what the most
            Some("listening") => {
                let (from, until) = (action["from"].as_i64().unwrap_or(0), action["until"].as_i64().unwrap_or(i64::MAX));
                Ok(crate::music_history::listening(&o.lib.read().unwrap_or_else(|e| e.into_inner()), from, until, &|t| words_of(self, t)))
            }
            Some("timesPlayed") => {
                let songs: Vec<TrackRef> = action["tracks"].as_array().ok_or("no songs")?.iter().filter_map(Value::as_str).map(|id| if space == ME { listed(id, &shared) } else { TrackRef::new(&space, id) }).collect();
                Ok(crate::music_history::times(&o.lib.read().unwrap_or_else(|e| e.into_inner()), &songs))
            }
            Some("forgetListening") => {
                let store = Store(self);
                o.lib.write().unwrap_or_else(|e| e.into_inner()).clear_history(&Mine(&store), now() as i64)?;
                shelf(self, &sitting)?.forget_played()?;
                Ok(json!({ "ok": true }))
            }
            // podcasts: followed in the person's own storage, listed and played from the web
            // speakers on this network: asked for by the person opening the picker, never in the background
            Some("outputs") => {
                let found = crate::music_cast::discover(None, std::time::Duration::from_secs(3), false);
                let mut c = casting().lock().unwrap_or_else(|e| e.into_inner());
                c.found = found;
                Ok(cast_json(&c))
            }
            // play what is playing on a speaker, from where it is; this device goes quiet
            Some("castStart") => {
                let current = casting().lock().unwrap_or_else(|e| e.into_inner()).cast.as_ref().map(|k| k.renderer.id.clone());
                let id = action["id"].as_str().map(str::to_string).or(current).ok_or("no speaker")?;
                let id = id.as_str();
                let renderer = casting().lock().unwrap_or_else(|e| e.into_inner()).found.iter().find(|r| r.id == id).cloned().ok_or("that speaker was not found")?;
                let p = player(self)?;
                // to the next or the previous song of the queue, from its start; this device stays quiet
                match action["advance"].as_str() { Some("next") => { p.pause(); p.next().map_err(refused)?; } Some("previous") => { p.pause(); p.previous().map_err(refused)?; } _ => {} }
                let (track, at) = { let s = p.status(); (s.track.ok_or("nothing is playing")?, s.position_ms) };
                let item = Maker { lib: o.lib.clone(), backend: backend(), offline_only: false, ready: Some(sitting.clone()) }.item(&track).map_err(|e| e.to_string())?;
                p.pause();
                let cast = crate::music_cast::Cast::start(renderer, &item, false)?;
                if at > 1000 { let _ = cast.seek(at); }
                let mut c = casting().lock().unwrap_or_else(|e| e.into_inner());
                if let Some(old) = c.cast.replace(cast) { old.stop(); }
                Ok(cast_json(&c))
            }
            Some("castDo") => {
                let c = casting().lock().unwrap_or_else(|e| e.into_inner());
                let k = c.cast.as_ref().ok_or("nothing is cast")?;
                match action["op"].as_str() {
                    Some("play") => k.play(), Some("pause") => k.pause(),
                    Some("seek") => k.seek(action["ms"].as_u64().unwrap_or(0)),
                    _ => Err("no such control".into()),
                }?;
                Ok(json!({ "ok": true }))
            }
            Some("castStatus") => {
                let c = casting().lock().unwrap_or_else(|e| e.into_inner());
                let Some(k) = c.cast.as_ref() else { return Ok(Value::Null) };
                let w = k.status()?;
                Ok(json!({ "to": k.renderer.name, "state": w.state, "ms": w.ms, "length": w.length }))
            }
            // back to this device
            Some("castStop") => {
                let mut c = casting().lock().unwrap_or_else(|e| e.into_inner());
                if let Some(k) = c.cast.take() { k.stop(); }
                Ok(cast_json(&c))
            }
            // other Subsonic servers: added with a check that the account works, listed without their passwords
            Some("servers") => {
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                Ok(json!({ "servers": m.servers().active().map(|(id, s)| json!({ "id": id, "name": s.name, "http": s.base.starts_with("http://") })).collect::<Vec<_>>() }))
            }
            Some("serverAdd") => {
                let (base, user, password) = (action["base"].as_str().ok_or("no address")?, action["user"].as_str().ok_or("no account")?, action["password"].as_str().unwrap_or_default());
                let srv = commonty_music_subsonic::client::Server::new(base, user, password)?;
                // asked once, so a wrong address or password is said now and not at the first song
                let salt = hex_id()?;
                commonty_music_subsonic::client::response(&crate::music_servers::Web(crate::music_remote::new_agent(false)).get(&srv.url("ping", &salt, &[]))?)?;
                let name = action["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(base).chars().take(100).collect::<String>();
                let id = hex_id()?;
                let store = Store(self);
                o.lib.write().unwrap_or_else(|e| e.into_inner()).add_server(&Mine(&store), &id, commonty_music_store::mine::Source { name, base: base.trim().trim_end_matches('/').into(), user: user.into(), password: password.into(), added: 0, at: now() as i64, removed: false })?;
                Ok(json!({ "id": id }))
            }
            Some("serverRemove") => {
                let store = Store(self);
                o.lib.write().unwrap_or_else(|e| e.into_inner()).remove_server(&Mine(&store), action["id"].as_str().ok_or("no server")?, now() as i64)?;
                Ok(json!({ "ok": true }))
            }
            Some("serverBrowse") | Some("serverAlbum") | Some("serverPlay") | Some("serverWarm") | Some("serverCover") => {
                use crate::music_servers as sv;
                let id = action["id"].as_str().ok_or("no server")?;
                let src = o.lib.read().unwrap_or_else(|e| e.into_inner()).servers().active().find(|(k, _)| k.as_str() == id).map(|(_, s)| s.clone()).ok_or("that server is not one of yours")?;
                let srv = sv::server_of(&src)?;
                let line = sv::line(&sitting, id);
                let web = sv::Web(line.clone());
                match action["do"].as_str() {
                    Some("serverBrowse") => sv::browse(&web, &srv, action["query"].as_str()),
                    Some("serverAlbum") => sv::album(&web, &sitting, id, &srv, action["album"].as_str().ok_or("no album")?),
                    Some("serverCover") => Ok(json!({ "name": sv::cover(&web, &sitting, id, &srv, action["cover"].as_str().ok_or("no cover")?)? })),
                    // a song asked for ahead (the pointer is over it): nothing is played, nothing queued
                    Some("serverWarm") => {
                        let (id, album, song) = (id.to_string(), action["album"].as_str().ok_or("no album")?.to_string(), action["song"].as_str().ok_or("no song")?.to_string());
                        let began = self.behind("music", move |s| { let _ = sv::warm(&web, &line, &id, &srv, &album, &song, s); }); // the press asks for it then
                        Ok(json!({ "ok": began }))
                    }
                    // the album from the song pressed; one a search found by itself
                    _ => {
                        let (refs, at) = sv::ready(&web, &line, id, &srv, action["album"].as_str().ok_or("no album")?, action["song"].as_str().ok_or("no song")?, &sitting)?;
                        Ok(status_json(&*play_ready(&refs, at)?, Some(&sitting)))
                    }
                }
            }
            // a directory search, only when the person searches: the words are all it is told
            Some("podcastSearch") => {
                use crate::music_podcast::Feeds as _;
                let url = commonty_music_core::podcast::directory_url(action["term"].as_str().ok_or("no words")?);
                let found = commonty_music_core::podcast::read_search(&crate::music_podcast::Web.text(&url)?)?;
                Ok(json!({ "found": found.iter().map(|f| json!({ "feed": f.feed, "title": f.title, "author": f.author })).collect::<Vec<_>>() }))
            }
            // the Internet Archive's audio: searched by the words alone, played by ranges
            Some("archiveSearch") => crate::music_archive::search(&crate::music_podcast::Web, action["words"].as_str().ok_or("no words")?),
            Some("archiveItem") => crate::music_archive::item(&crate::music_podcast::Web, &sitting, action["id"].as_str().ok_or("no item")?),
            // a file asked for ahead (the pointer is over it, or it is the next one): opened, its first seconds fetched, nothing played
            Some("archiveWarm") => {
                let (id, file) = (action["id"].as_str().ok_or("no item")?.to_string(), action["file"].as_str().ok_or("no file")?.to_string());
                let began = self.behind("music", move |s| { let _ = crate::music_archive::warm(&crate::music_podcast::Web, &id, &file, &crate::music_remote::Remote::open, s); });
                Ok(json!({ "ok": began }))
            }
            // an item's own picture, fetched once for the sitting and then shown as `mu/ia-<item>`
            Some("archiveCover") => {
                let id = action["id"].as_str().ok_or("no item")?.to_string();
                crate::music_archive::cover(&crate::music_podcast::Web, &sitting, &id)?;
                Ok(json!({ "name": crate::music_archive::cover_name(&id) }))
            }
            // the item from the file pressed, where the Archive has said the sizes of all its files
            Some("archivePlay") => {
                use crate::{music_archive as ia, music_podcast::Web, music_remote::Remote};
                let (id, file) = (action["id"].as_str().ok_or("no item")?, action["file"].as_str().ok_or("no file")?);
                let (refs, at) = match ia::whole(&Web, id, file, &sitting)? { Some(all) => all, None => (vec![ia::prepare(&Web, id, file, &Remote::open, &sitting)?.0], 0) };
                Ok(status_json(&*play_ready(&refs, at)?, Some(&sitting)))
            }
            // the names in the queue that are not the library's, by their ids there
            Some("queued") => {
                let queue = player_slot().lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|p| p.snapshot().queue).unwrap_or_default();
                Ok(queue.iter().filter(|t| t.space != space).filter_map(|t| Some((t.id.clone(), if t.space == crate::music_podcast::SPACE { crate::music_podcast::look(&*crate::music_podcast::who(&t.id, &sitting)?) } else { words_of(self, t)? }))).collect::<serde_json::Map<_, _>>().into())
            }
            // the catalogues (catalogue/, docs/design/music.md): Home, search, suggestions and albums
            // from what is kept here, a source asked behind them
            Some("catalogueHome") => {
                let shelf = shelf(self, &sitting)?;
                let mut home = shelf.home();
                let (songs, more) = shelf.songs();
                home["songs"] = json!(songs);
                home["asking"] = json!(shelf.is_filling());
                // new episodes of what the person follows, their feeds asked behind the page
                let followed: Vec<crate::podcast_news::Followed> = o.lib.read().unwrap_or_else(|e| e.into_inner()).subscriptions().active().map(|(f, s)| (f.clone(), s.played.clone())).collect();
                let (episodes, stale) = crate::podcast_news::home(&shelf, &followed, now());
                home["episodes"] = json!(episodes);
                if stale && action["kept"] != true {
                    let shelf = shelf.clone();
                    self.behind("music", move |s| {
                        let feeds: Vec<String> = followed.into_iter().map(|f| f.0).collect();
                        crate::podcast_news::refresh(&shelf, &crate::music_podcast::Web, &feeds, now(), &|| s.now(), &|| s.device().tell_page("music"));
                    });
                }
                // `kept`: only drawn again, as after a row came
                if (home["old"] == true || more) && action["kept"] != true {
                    home["asking"] = json!(self.behind("music", move |s| {
                        let device = s.device();
                        // this sitting alone: not on into the next one after a lock
                        let filling = shelf.filling();
                        // the songs of the popular row before the rows further down
                        let songs = std::cell::Cell::new(true);
                        shelf.refresh(&|| s.now(), &|| {
                            device.tell_page("music");
                            if songs.replace(false) { shelf.refresh_songs(&|| s.now(), &|| device.tell_page("music")); device.tell_page("music"); }
                        });
                        device.tell_page("music");
                        shelf.refresh_songs(&|| s.now(), &|| {});
                        drop(filling);
                        // and once at the end, whatever came: a Home with no row at all waits for no more
                        device.tell_page("music");
                    }));
                }
                Ok(home)
            }
            Some("catalogueRow") => shelf(self, &sitting)?.row(word(action, "source")?, word(action, "key")?, action["kept"] == true),
            Some("catalogueSearch") => shelf(self, &sitting)?.search(word(action, "source")?, word(action, "words")?, action["turn"].as_u64().ok_or("no turn")?, action["kept"] == true,
                &|| std::thread::sleep(crate::catalogue::shelf::PAUSE)),
            Some("catalogueSuggest") => {
                let shelf = shelf(self, &sitting)?;
                let own = o.lib.read().unwrap_or_else(|e| e.into_inner());
                let other = (space != ME).then(|| l.lib.read().unwrap_or_else(|e| e.into_inner()));
                let m = other.as_ref().unwrap_or(&own);
                Ok(shelf.suggest(word(action, "words")?, names_stamp(m, &own), || own_names(m, &own)))
            }
            Some("catalogueRecent") => {
                let shelf = shelf(self, &sitting)?;
                match action["op"].as_str() {
                    Some("add") => shelf.searched(word(action, "words")?)?,
                    Some("remove") => shelf.forget_search(word(action, "words")?)?,
                    Some("clear") => shelf.forget_searches()?,
                    Some("clearPlayed") => shelf.forget_played()?,
                    _ => return Err("not something Music does".into()),
                }
                Ok(json!({ "recent": shelf.recent()? }))
            }
            Some("catalogueAlbum") => shelf(self, &sitting)?.album(word(action, "source")?, word(action, "id")?, action["kept"] == true),
            Some("catalogueArtist") => shelf(self, &sitting)?.artist(word(action, "source")?, word(action, "name")?, action["kept"] == true),
            // saved or no longer: what is kept of it is what its catalogue said, never the page's words
            Some("catalogueSave") => {
                use commonty_music_store::mine::Record;
                let (source, id, on) = (word(action, "source")?, word(action, "id")?, action["on"] == true);
                let was = o.lib.read().unwrap_or_else(|e| e.into_inner()).saved().items.get(&format!("{source}/{id}")).cloned();
                let r = match was {
                    Some(r) => r,
                    None if !on => return Ok(json!({ "ok": true })),
                    None => { let f = shelf(self, &sitting)?.found(source, id)?; Record { source: f.source, id: f.id, title: f.title, by: f.by, cover: f.cover, at: 0, removed: false } }
                };
                let store = Store(self);
                o.lib.write().unwrap_or_else(|e| e.into_inner()).save_record(&Mine(&store), Record { at: now() as i64, removed: !on, ..r })?;
                Ok(json!({ "ok": true }))
            }
            // asked ahead, before a press: the start of the song that would play, or (`next`) of the few
            // after the one that plays. Nothing is queued by it and nothing counts as played
            Some("catalogueWarm") => {
                use crate::music_podcast::Ready as _;
                if action["next"] == true {
                    let snap = player(self)?.snapshot();
                    // one after the other, behind the song that plays; one not there yet is asked for by the press
                    let next: Vec<_> = snap.order.iter().skip(snap.at + 1).take(NEXT_AHEAD).filter_map(|&i| Some(sitting.get(&snap.queue.get(i)?.id)?.1)).collect();
                    for r in &next { sitting.ahead(r); }
                    self.behind("music", move |_| for r in next { let _ = r.warm_behind(); });
                    return Ok(json!({ "ok": true }));
                }
                // what the page shows, in its order; not where the network is paid for by what it carries
                if let Some(all) = action["shown"].as_array() {
                    let text = |v: &Value| v.as_str().map(str::to_string);
                    let shown: Vec<crate::catalogue::Shown> = all.iter().filter_map(|x| Some((text(&x["source"])?, text(&x["id"])?, text(&x["song"])))).collect();
                    let shelf = shelf(self, &sitting)?;
                    let look = shelf.show();
                    let began = self.behind("music", move |s| {
                        if crate::music_network::metered() { return; }
                        crate::catalogue::warm_shown(&shown, &|source, id| shelf.streams_shown(source, id), s, &|| s.now() && shelf.still_shown(look));
                    });
                    return Ok(json!({ "ok": began }));
                }
                let (shelf, source, id, song) = (shelf(self, &sitting)?, word(action, "source")?.to_string(), word(action, "id")?.to_string(), action["song"].as_str().map(str::to_string));
                let began = self.behind("music", move |s| { let _ = shelf.streams(&source, &id).and_then(|(page, songs)| crate::catalogue::warm(&page, &songs, song.as_deref(), s)); }); // the same
                Ok(json!({ "ok": began }))
            }
            // the album from the song pressed, or from its first
            Some("cataloguePlay") => {
                let shelf = shelf(self, &sitting)?;
                let press = shelf.press();
                let (page, songs) = shelf.streams_when_back(word(action, "source")?, word(action, "id")?, &*crate::music_remote::up_of(self), &|| sitting.now() && shelf.still_pressed(press))?;
                let (refs, start) = crate::catalogue::ready(&page, &songs, action["song"].as_str(), &sitting)?;
                let queue = LockedQueue::build(&Maker { lib: o.lib.clone(), backend: backend(), offline_only: false, ready: Some(sitting.clone()) }, &refs).map_err(|e| e.to_string())?;
                let p = player(self)?;
                if !shelf.still_pressed(press) { return Err("something else was chosen since".into()); }
                crate::music_podcast::Ready::pressed(&sitting, refs.get(start).map_or("", |r| &r.id));
                p.set_queue_since(queue, start, pressed).map_err(refused)?;
                // it plays: a list of what was played that cannot be written does not stop it
                let _ = shelf.has_played(&page.found);
                Ok(status_json(&p, Some(&sitting)))
            }
            // a song that goes on into others like it (`track`, or `source` with `id` and `song`), or, with
            // neither, the mix from what was played
            Some("radio") => {
                use crate::catalogue::mix::{near, weave, Dice, Pick, Pool};
                let shelf = shelf(self, &sitting)?;
                let press = shelf.press();
                let mut dice = Dice(u64::from_le_bytes(commonty_storage::crypto::random_bytes::<8>().map_err(|e| e.to_string())?));
                // a family's song goes on into others of its library
                let from_lib = action["track"].as_str().map_or_else(|| Ok(o.clone()), of)?.lib;
                let maker = || Maker { lib: o.lib.clone(), backend: backend(), offline_only: false, ready: Some(sitting.clone()) };
                let own_near = |id: &str, dice: &mut Dice| near(id, o.lib.read().unwrap_or_else(|e| e.into_inner()).tracks(), dice);
                let own = |ids: Vec<String>| ids.into_iter().map(Pick::Own).collect::<Vec<_>>();
                let records = |all: Vec<crate::catalogue::Found>| all.into_iter().map(Pick::Record).collect::<Vec<_>>();
                // the song that sounds first, at once; what follows it is worked out behind
                enum From { Own(String), Far(crate::catalogue::Found, String), Mix }
                let (first, from, mut pool) = if let Some(id) = action["track"].as_str() {
                    (listed(id, &shared), From::Own(id.into()), None)
                } else if action["id"].is_string() {
                    let (page, mut songs) = shelf.streams_when_back(word(action, "source")?, word(action, "id")?, &*crate::music_remote::up_of(self), &|| sitting.now() && shelf.still_pressed(press))?;
                    let at = match action["song"].as_str() { Some(id) => songs.iter().position(|(s, _)| s.id == id).ok_or("that song is not there any more")?, None => 0 };
                    if at >= songs.len() { return Err("nothing in it plays here".into()); }
                    let song = songs.swap_remove(at);
                    let id = song.0.id.clone();
                    (crate::catalogue::ready(&page, &[song], None, &sitting)?.0.remove(0), From::Far(page.found, id), None)
                } else {
                    let (far, mine) = shelf.after_played(&mut dice);
                    let close = mine.iter().flat_map(|id| own_near(id, &mut dice).0.into_iter().take(4)).collect::<Vec<_>>();
                    let mut mine = weave(vec![mine, close]);
                    if mine.is_empty() { mine = dice.mix(o.lib.read().unwrap_or_else(|e| e.into_inner()).tracks().map(|t| t.id.clone()).collect()); }
                    let mut pool = Pool::new(weave(vec![records(far), own(mine)]), None, Dice(dice.below(usize::MAX) as u64));
                    let (mut got, _) = radio_next(1, &mut pool, &shelf, &o.lib, &sitting);
                    let (r, _) = got.pop().ok_or("Nothing to play was reached just now")?;
                    (r, From::Mix, Some(pool))
                };
                let queue = LockedQueue::build(&maker(), std::slice::from_ref(&first)).map_err(|e| e.to_string())?;
                let p = player(self)?;
                if !shelf.still_pressed(press) { return Err("something else was chosen since".into()); }
                crate::music_podcast::Ready::pressed(&sitting, &first.id);
                p.set_queue_since(queue, 0, pressed).map_err(refused)?;
                let of = p.alive();
                // what was pressed counts as played; one that cannot be written stops nothing
                match &from {
                    From::Own(id) if !shared.contains_key(id) && !o.lib.read().unwrap_or_else(|e| e.into_inner()).settings().history_paused => { let _ = shelf.own_played(id); }
                    From::Far(f, _) => { let _ = shelf.has_played(f); }
                    _ => {}
                }
                let (lib, back, player) = (from_lib, backend(), p.clone());
                self.behind("music", move |s| {
                    let pool = pool.take().unwrap_or_else(|| {
                        let all = |lib: &RwLock<Music>| lib.read().unwrap_or_else(|e| e.into_inner()).tracks().map(|t| t.id.clone()).collect::<Vec<_>>();
                        let next = Dice(dice.below(usize::MAX) as u64);
                        match &from {
                            From::Own(id) => {
                                let (mine, genres) = near(id, lib.read().unwrap_or_else(|e| e.into_inner()).tracks(), &mut dice);
                                let far = if genres.is_empty() { Vec::new() } else { shelf.of_genres(&genres, &mut dice) };
                                // nothing like it anywhere: the person's other songs
                                let mine = if mine.is_empty() && far.is_empty() { dice.mix(all(&lib)) } else { mine };
                                Pool::new(weave(vec![own(mine), records(far)]), Some((&Pick::Own(id.clone()), "")), next)
                            }
                            From::Far(f, song) => {
                                let near = shelf.near(f, false, &mut dice);
                                Pool::new([records(near), vec![Pick::Record(f.clone())]].concat(), Some((&Pick::Record(f.clone()), song)), next)
                            }
                            From::Mix => Pool::new(Vec::new(), None, next),
                        }
                    });
                    let radio = Arc::new(Radio { of, lib: lib.clone(), pool: Mutex::new(pool), down: Mutex::new(None) });
                    if !radio.of.is() { return; } // something else plays by now
                    s.memory(|r: &mut Going| r.0 = Some(radio.clone()));
                    radio_on(s.device(), radio, shelf, lib, back, player);
                });
                Ok(status_json(&p, Some(&sitting)))
            }
            // a podcast's own picture, fetched once for the sitting as an Archive item's is
            Some("podcastCover") => Ok(json!({ "name": crate::music_podcast::cover(&crate::music_podcast::Web, &sitting, action["url"].as_str().ok_or("no address")?, action["image"].as_str())? })),
            Some("podcasts") => {
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                Ok(json!({ "feeds": m.subscriptions().active().map(|(u, s)| json!({ "feed": u, "title": s.title })).collect::<Vec<_>>() }))
            }
            Some("podcastShow") | Some("podcastFollow") => {
                let url = action["url"].as_str().ok_or("no address")?.trim().to_string();
                use crate::music_podcast as pc;
                // the page asks for it anew; followed from the page, it is what the page shows
                let show = if action["do"] == "podcastFollow" { pc::lately(&pc::Web, &sitting, &url)? } else { pc::read_anew(&pc::Web, &sitting, &url)? };
                let store = Store(self);
                if action["do"] == "podcastFollow" {
                    o.lib.write().unwrap_or_else(|e| e.into_inner()).subscribe(&Mine(&store), &url, &show.title, now() as i64)?;
                }
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                let played = m.subscriptions().feeds.get(&url).map(|s| s.played.clone()).unwrap_or_default();
                let mut v = crate::music_podcast::show_json(&url, &show, &played);
                v["followed"] = json!(m.subscriptions().active().any(|(u, _)| *u == url));
                Ok(v)
            }
            Some("podcastEpisode") => {
                let (url, episode) = (action["url"].as_str().ok_or("no address")?, action["episode"].as_str().ok_or("no episode")?);
                let show = crate::music_podcast::lately(&crate::music_podcast::Web, &sitting, url)?;
                let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
                crate::music_podcast::episode(url, &show, episode, m.subscriptions().feeds.get(url).and_then(|s| s.played.get(episode)))
            }
            Some("podcastChapters") => {
                let (url, episode) = (action["url"].as_str().ok_or("no address")?, action["episode"].as_str().ok_or("no episode")?);
                let show = crate::music_podcast::lately(&crate::music_podcast::Web, &sitting, url)?;
                crate::music_podcast::chapters(&crate::music_podcast::Web, &show, episode)
            }
            Some("podcastUnfollow") => {
                let store = Store(self);
                o.lib.write().unwrap_or_else(|e| e.into_inner()).unsubscribe(&Mine(&store), action["url"].as_str().ok_or("no address")?, now() as i64)?;
                Ok(json!({ "ok": true }))
            }
            // an OPML list read, for the person to choose from: nothing is followed by reading it
            Some("podcastList") => {
                let list = commonty_music_core::podcast::read_opml(action["text"].as_str().ok_or("no text")?)?;
                Ok(json!({ "feeds": list.iter().map(|(u, n)| json!({ "feed": u, "title": n })).collect::<Vec<_>>() }))
            }
            // an episode asked for ahead (the pointer is over it): opened, its first seconds fetched, nothing played
            Some("podcastWarm") => {
                let (url, episode) = (action["url"].as_str().ok_or("no address")?.to_string(), action["episode"].as_str().ok_or("no episode")?.to_string());
                let began = self.behind("music", move |s| { let _ = crate::music_podcast::warm(&crate::music_podcast::Web, &url, &episode, &crate::music_remote::Remote::open, s); }); // the press asks for it then
                Ok(json!({ "ok": began }))
            }
            Some("podcastPlay") => {
                let (url, episode) = (action["url"].as_str().ok_or("no address")?, action["episode"].as_str().ok_or("no episode")?);
                let show = crate::music_podcast::lately(&crate::music_podcast::Web, &sitting, url)?;
                let (r, _) = crate::music_podcast::prepare(url, &show, episode, &crate::music_remote::Remote::open, &sitting)?;
                // from where the person left it, when they did
                let at = o.lib.read().unwrap_or_else(|e| e.into_inner()).subscriptions().feeds.get(url).and_then(|s| s.played.get(episode)).filter(|p| !p.done).map(|p| p.ms);
                let p = play_ready(std::slice::from_ref(&r), 0)?;
                // a chapter pressed is where it begins
                let at = action["ms"].as_u64().or(at.filter(|ms| *ms > 5_000));
                if let Some(ms) = at { let _ = p.seek(ms); }
                Ok(status_json(&p, Some(&sitting)))
            }
            // where the person has got to in the episode playing, kept in their storage
            Some("podcastPlace") => {
                let p = player(self)?;
                let s = p.status();
                let Some(t) = s.track.filter(|t| t.space == crate::music_podcast::SPACE) else { return Ok(json!({ "ok": false })) };
                let Some(w) = crate::music_podcast::who(&t.id, &sitting).filter(|w| !w.feed.is_empty()) else { return Ok(json!({ "ok": false })) };
                let done = crate::music_history::to_its_end(s.position_ms, s.length_ms);
                let store = Store(self);
                o.lib.write().unwrap_or_else(|e| e.into_inner()).listened(&Mine(&store), &w.feed, &w.episode, s.position_ms, done, now() as i64)?;
                Ok(json!({ "ok": true }))
            }
            Some("subsonic") => crate::music_server::act(self, app, &o, action, pin),
            Some("foldersView") => crate::music_folders::view(self),
            Some("foldersRemove") => crate::music_folders::remove(self, action["at"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(usize::MAX)),
            Some("foldersNow") => { crate::music_folders::look(self); Ok(json!({ "ok": true })) }
            Some("importState") => Ok(self.music_import_state()),
            _ => Err("no such action".into()),
        };
        save_queue_state(self, &sitting, crate::music_queue::EVERY_MS);
        #[cfg(target_os = "android")]
        crate::music_phone::show(&sitting);
        keep_while_playing(&sitting, crate::music_queue::LOOK_MS, crate::music_queue::EVERY_MS);
        out
    }

    fn music_library(&self, action: &Value) -> Result<Value, String> {
        self.unlocked_here()?;
        let o = opened(self)?;
        match action["do"].as_str() {
            Some("open") => Ok(library_json(&o.lib.read().unwrap_or_else(|e| e.into_inner()), &o.token)),
            // behind the first screen: what other devices added
            Some("refresh") => {
                let store = Store(self);
                let mine = Mine(&store);
                refresh_library(&o.lib, &store, &mine, now() as i64)?;
                // what was emptied from Trash a month ago is freed; while that cannot be, it waits, and nobody is told
                if let Err(e) = o.lib.write().unwrap_or_else(|e| e.into_inner()).finish_emptied(&store, &mine, now() as i64, &nobody) { eprintln!("music: Trash is emptied later: {e}"); }
                // a song brought back after its file was freed, and the file is here: stored again, behind
                if !o.lib.read().unwrap_or_else(|e| e.into_inner()).lost_files().is_empty() && !STORING.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    let lib = o.lib.clone();
                    if !self.behind("music", move |s| {
                        store_lost(&lib, &Store(s.device()));
                        STORING.store(false, std::sync::atomic::Ordering::SeqCst);
                    }) { STORING.store(false, std::sync::atomic::Ordering::SeqCst); } // locked: the next look
                }
                Ok(json!({ "ok": true }))
            }
            Some("remove") => {
                let store = Store(self);
                let id = action["track"].as_str().ok_or("no track")?;
                o.lib.write().unwrap_or_else(|e| e.into_inner()).remove(&store, id, now() as i64)?;
                Ok(json!({ "ok": true }))
            }
            Some("trash") => Ok(trash_json(&o.lib.read().unwrap_or_else(|e| e.into_inner()))),
            // the ones the person kept, as a playlist of their own
            Some("playlistSave") => {
                let store = Store(self);
                let ids: Vec<&str> = action["tracks"].as_array().ok_or("no songs")?.iter().filter_map(Value::as_str).collect();
                // before the library is held for the change: it is read here
                let shared = shared_of(self, &o.lib, &named(action));
                save_playlist(&mut o.lib.write().unwrap_or_else(|e| e.into_inner()), &Mine(&store), action["name"].as_str().unwrap_or_default(), &ids, &shared, now() as i64)
            }
            _ => Err("not a request of the library's".into()),
        }
    }

    /// The person picked files or folders in the system's dialog: Import
    /// runs on a thread of its own and `importState` says how far it is.
    /// `action` says which library they go into: the one shown when the dialog was asked for.
    fn music_import_picked(&self, picked: Vec<PathBuf>, action: &Value) -> Result<Value, String> {
        self.unlocked_here()?;
        let (files, unread) = walk_audio(&picked);
        import(self, files.into_iter().map(Picked::at).collect(), unread, &space_of(action)?)
    }

    #[cfg(target_os = "android")]
    fn music_import_files(&self, picked: Vec<Picked>, action: &Value) -> Result<Value, String> {
        self.unlocked_here()?;
        import(self, picked.into_iter().filter(|d| is_audio(Path::new(&d.name))).take(MOST_FILES).collect(), Vec::new(), &space_of(action)?)
    }

    fn music_folders_add(&self, folders: Vec<PathBuf>) -> Result<Value, String> {
        self.unlocked_here()?;
        crate::music_folders::add(self, folders)
    }
    /// The watched folders looked through for new songs, behind the window
    fn music_folders_look(&self) { crate::music_folders::look(self); }

    fn music_import_state(&self) -> Value {
        let s = self.this_sitting().and_then(|s| s.memory(|st: &mut Importing| st.clone())).unwrap_or_default();
        // `noRoom`: the disk is too full to keep them here until the storage is free
        json!({ "running": s.running, "done": s.done, "total": s.total, "added": s.added, "there": s.there, "noRoom": self.saves("music").waits_for_room(),
            "failed": s.failed.iter().map(|(n, e)| json!({ "file": n, "why": e })).collect::<Vec<_>>() })
    }

    /// A cover for the `photo:` scheme: "/<token>/mu/<picture>", this
    /// device's copy first, else storage; or "/<token>/mr/<source>/<id>", a
    /// catalogue's record.
    fn music_art(&self, path: &str) -> Result<Vec<u8>, String> {
        self.unlocked_here()?;
        let mut parts = path.trim_start_matches('/').splitn(3, '/');
        let token = parts.next().unwrap_or_default();
        let mut all = open().lock().unwrap_or_else(|e| e.into_inner()).iter()
            .filter(|((dir, _), _)| *dir == self.dir).map(|((_, space), o)| (space.clone(), o.clone())).collect::<Vec<_>>();
        if !all.iter().any(|(_, o)| o.token == token) { return Err("not open".into()); }
        let kind = parts.next();
        let name = parts.next().unwrap_or_default();
        if kind == Some("mr") {
            let (source, id) = name.split_once('/').ok_or("no such picture")?;
            return shelf(self, &self.this_sitting().ok_or("Commonty is locked")?)?.cover(source, id);
        }
        if kind != Some("mu") { return Err("no such picture".into()); }
        if let Some(a) = self.this_sitting().and_then(|s| crate::music_podcast::Ready::picture(&s, name)) { return Ok(a.to_vec()); }
        // the queue and the playlists show songs of other libraries too: whichever has it here, then the one shown
        for (_, o) in &all { if let Some(a) = o.lib.read().unwrap_or_else(|e| e.into_inner()).art_local(name) { return Ok(a.to_vec()); } }
        all.sort_by_key(|(_, o)| (!o.lib.read().unwrap_or_else(|e| e.into_inner()).tracks().any(|t| t.art.as_deref() == Some(name)), o.token != token));
        let (space, o) = all.first().ok_or("not open")?;
        let a = read_free(&o.lib, reader(self, space).as_ref(), |m, b| m.art(b, name))?;
        Ok(a.to_vec())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use commonty_music_play::{NullOutput, OutFormat};
    use std::collections::BTreeMap;

    /// None is in the slot at the start of a turn (turn_test.rs)
    #[cfg(unix)]
    pub(crate) fn no_player() { *player_slot().lock().unwrap_or_else(|e| e.into_inner()) = None; }

    #[derive(Default)]
    pub(crate) struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);
    impl Blobs for Mem {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).cloned().ok_or_else(|| format!("no {n}")) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(n.into(), b.to_vec()); Ok(()) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().remove(n); Ok(()) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
            Ok(self.0.lock().unwrap().iter().filter(|(k, _)| k.starts_with(p)).map(|(k, v)| (k.clone(), v.len().to_string())).collect())
        }
        fn age(&self) -> Option<i64> { Some(0) }
    }

    struct Through { lib: Arc<RwLock<Music>>, mem: Arc<Mem> }
    impl Backend for Through {
        fn range(&self, track: &str, q: Quality, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
            self.lib.read().unwrap().track_range(&*self.mem, track, q, start, len)
        }
    }

    // a one-second mono tone as a WAV file
    pub(crate) fn wav(rate: u32, seconds: u32, pitch: f64) -> Vec<u8> {
        let n = rate * seconds;
        let mut d = Vec::new();
        for i in 0..n { d.extend_from_slice(&(((i as f64 * pitch).sin() * 8000.0) as i16).to_le_bytes()); }
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + d.len() as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&(rate * 2).to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(d.len() as u32).to_le_bytes());
        w.extend_from_slice(&d);
        w
    }

    #[test]
    fn an_aac_file_goes_in_and_its_sound_is_read() {
        let (src, db) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let file = src.path().join("Low Tide.aac");
        std::fs::write(&file, [0xff, 0xf1, 0x50, 0x80, 0x01, 0xbf, 0xfc, 0x21, 0x10, 0x04, 0x60, 0x8c, 0x1c].repeat(430)).unwrap();
        let mem = Arc::new(Mem::default());
        let lib = RwLock::new(Music::open(db.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap());
        let done = import_files(&lib, &*mem, &audio_files(std::slice::from_ref(&file)), 100, &|_| {});
        assert_eq!((done.added.len(), done.failed), (1, Vec::new()));
        let mut d = commonty_music_play::decode::Decoder::open(Arc::new(FileSource::new(Box::new(std::fs::File::open(&file).unwrap())).unwrap()), 0, 0, None).unwrap();
        let mut out = Vec::new();
        while d.read(&mut out).unwrap() {}
        assert_eq!((d.rate(), d.channels()), (44_100, 2));
        assert!(out.len().abs_diff(430 * 1024 * 2) <= 2048, "{}", out.len());
    }

    // the device's stand-in is Unix's alone
    #[cfg(unix)]
    #[test]
    fn a_radio_is_given_more_songs_behind_and_a_queue_chosen_since_is_left_alone() {
        use crate::catalogue::mix::{near, Dice, Pick, Pool};
        let (tmp, src, db) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let d = crate::turn_test::alone(tmp.path());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let sitting = d.this_sitting().unwrap();
        for i in 0..8u32 { std::fs::write(src.path().join(format!("{i}.wav")), wav(8000, 1, 0.1 + f64::from(i) / 50.0)).unwrap(); }
        let mem = Arc::new(Mem::default());
        let lib = Arc::new(RwLock::new(Music::open(db.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap()));
        let done = import_files(&lib, &*mem, &audio_files(&[src.path().to_path_buf()]), 100, &|_| {});
        assert_eq!(done.added.len(), 8, "{:?}", done.failed);
        let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem });
        let queue = |id: &str| LockedQueue::build(&Maker { lib: lib.clone(), backend: backend.clone(), offline_only: false, ready: None }, &[TrackRef::new(ME, id)]).unwrap();
        let (out, _clock) = NullOutput::new(OutFormat { rate: 8000, channels: 1 });
        let p = Arc::new(Player::new(Box::new(out), 7).unwrap());
        let first = done.added[0].clone();
        p.set_queue(queue(&first), 0).unwrap();
        // where it was started from stays with this queue, more songs in it or not
        let from = json!({ "name": "Night Ferry", "to": { "kind": "album", "id": "a1" } });
        let mut v = status_json(&p, Some(&sitting));
        assert!(v["from"].is_null());
        started_from(&p, &sitting, &json!({ "name": "x".repeat(FROM_MOST) }), &mut v);
        assert!(v["from"].is_null(), "too long to keep");
        started_from(&p, &sitting, &from, &mut v);
        assert_eq!(v["from"], from);
        // no names on them: nothing is near, and the pool is the rest of the music
        assert!(near(&first, lib.read().unwrap().tracks(), &mut Dice(1)).0.is_empty());
        let pool = Pool::new(done.added.iter().cloned().map(Pick::Own).collect(), Some((&Pick::Own(first.clone()), "")), Dice(2));
        let radio = Arc::new(Radio { of: p.alive(), lib: lib.clone(), pool: Mutex::new(pool), down: Mutex::new(None) });
        let more = || radio_on(&d, radio.clone(), shelf(&d, &sitting).unwrap(), lib.clone(), backend.clone(), p.clone());
        let until = |n: usize| { let t = std::time::Instant::now(); while p.snapshot().queue.len() < n { assert!(t.elapsed().as_secs() < 20, "{} songs", p.snapshot().queue.len()); std::thread::sleep(std::time::Duration::from_millis(5)); } };
        more();
        until(1 + RADIO_MORE);
        drop(radio.pool.lock().unwrap());
        more();
        until(8);
        assert_eq!(status_json(&p, Some(&sitting))["from"], from);
        let ids: std::collections::HashSet<String> = p.snapshot().queue.into_iter().map(|r| r.id).collect();
        assert_eq!((ids.len(), p.snapshot().at), (8, 0), "each once, and the first still plays");
        // all played: it is not looked at every second any more
        drop(radio.pool.lock().unwrap());
        more();
        let t = std::time::Instant::now();
        while radio.down.lock().unwrap().is_none() { assert!(t.elapsed().as_secs() < 20); std::thread::sleep(std::time::Duration::from_millis(5)); }
        // something else was chosen: what the radio still finds is not put behind it
        p.set_queue(queue(&first), 0).unwrap();
        assert!(!radio.of.is());
        assert_eq!(p.add(&radio.of, queue(&done.added[1])), Ok(false));
        assert_eq!(p.snapshot().queue.len(), 1);
        assert!(status_json(&p, Some(&sitting))["from"].is_null(), "nor said to be where it is from");
    }

    #[test]
    fn folders_are_walked_for_songs_only_and_a_picked_file_is_taken_as_it_is() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/b")).unwrap();
        for f in ["a/one.flac", "a/b/two.MP3", "a/notes.txt", "a/cover.jpg", "three.opus"] { std::fs::write(d.path().join(f), b"x").unwrap(); }
        let got = walk_audio(&[d.path().to_path_buf()]).0;
        let names: Vec<_> = got.iter().map(|p| p.strip_prefix(d.path()).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(names, ["a/b/two.MP3", "a/one.flac", "three.opus"]);
        // a file picked by name that is not a song is not taken
        assert!(audio_files(&[d.path().join("a/notes.txt")]).is_empty());
        // a folder that is not there is said, not skipped
        let (none, said) = walk_audio(&[d.path().join("no/such/folder")]);
        assert!(none.is_empty() && said.len() == 1 && said[0].0.ends_with("no/such/folder"), "{said:?}");
    }

    // every name Music makes is hidden from Files, and what Files shows Music does not take as its own
    #[test]
    fn files_and_music_agree_on_whose_a_file_is() {
        use commonty_music_core::names::{Library, Personal};
        let id = "0123456789abcdef0123456789abcdef";
        let mbid = "01234567-89ab-cdef-0123-456789abcdef";
        let lib = [Library::track(id), Library::lyrics(id), Library::looked_up(mbid), Library::art(&id[..24]), Library::original(id), Library::small(id), Library::gone(id), Some(Library::settings())];
        let own = [Personal::playlist(id), Personal::marks(ME), Personal::history("desk", "2026-12"), Some(Personal::podcasts()), Some(Personal::servers()), Some(Personal::folders()), Some(Personal::saved()), Some(Personal::stations()), Some(Personal::settings()), Some(Personal::covers()), Some(Personal::queue())];
        for n in lib.iter().flatten().map(|n| n.as_str()).chain(own.iter().flatten().map(|n| n.as_str())) {
            assert!(own_file(n) && own_file(&format!("{n} (conflict from desk)")), "{n}");
        }
        assert!(lib.iter().all(Option::is_some) && own.iter().all(Option::is_some));
    }

    /// Storage as the app gives it to the library: listed through `own_file`
    /// (as `Store::list`), what is read, changed and removed written down.
    struct Shared<'a>(&'a Mem, Mutex<Vec<String>>);
    impl Shared<'_> {
        fn did(&self, op: &str, n: &str) { self.1.lock().unwrap().push(format!("{op} {n}")); }
    }
    impl Blobs for Shared<'_> {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.did("get", n); self.0.get(n) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.did("put", n); self.0.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.did("delete", n); self.0.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { Ok(self.0.list(p)?.into_iter().filter(|(n, _)| own_file(n)).collect()) }
        fn age(&self) -> Option<i64> { Some(0) }
    }

    // a person's own files in a folder called music: never read, changed or
    // freed as Music's, before the app is used, after, and by its clean-up
    #[test]
    fn a_persons_own_music_folder_is_never_read_changed_or_freed() {
        let d = tempfile::tempdir().unwrap();
        let mem = Mem::default();
        let theirs = ["music/song.mp3", "music/t/notes.txt", "music/gone/list", "music/o/x", "music/c/x", "music/p/party.mp3", "music/p/pl/party", "music/p/h/desk/june"];
        for n in theirs { mem.put(n, n.as_bytes()).unwrap(); }
        let shared = Shared(&mem, Mutex::default());
        let mine = Mine(&shared);
        let check = |when: &str| {
            for did in shared.1.lock().unwrap().drain(..) { assert!(!theirs.iter().any(|n| did.ends_with(&format!(" {n}"))), "{when}: {did}"); }
            for n in theirs { assert_eq!(mem.get(n).unwrap(), n.as_bytes(), "{when}: {n}"); }
        };
        let mut m = Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap();
        m.refresh(&shared, &mine, &nobody, 1_000).unwrap();
        assert!(m.tracks().next().is_none() && m.history().is_empty() && m.playlists().next().is_none());
        check("before use");
        let read = tags::Read {
            container: tags::Container::Flac, codec: tags::Codec::Flac, rate: 44100, channels: 2, depth: Some(16), length_ms: Some(180_000),
            bitrate: None, delay: 0, padding: 0, pictures: vec![], lyrics: Default::default(), tags: Tags { title: Some("Mine".into()), ..Default::default() },
        };
        let open = || -> std::io::Result<Box<dyn Read>> { Ok(Box::new(Cursor::new(vec![9u8; 3000]))) };
        let id = m.add_file(&shared, &open, &read, Tags::default(), None, 100).unwrap();
        m.remove(&shared, &id, 1_000).unwrap();
        let day = 86_400;
        m.purge(&shared, &mine, 1_000 + 31 * day, &nobody).unwrap();
        assert_eq!(m.purge(&shared, &mine, 1_000 + 39 * day, &nobody).unwrap(), 1, "the song itself is freed");
        m.refresh(&shared, &mine, &nobody, 1_000 + 39 * day).unwrap();
        check("after use");
        assert!(m.history().is_empty() && m.playlists().next().is_none());
    }

    // a lock lets the open library and its token go: no cover is given for
    // the old token, locked or after, and the unlock opens a fresh library
    #[cfg(unix)]
    #[test]
    fn a_lock_lets_the_library_and_its_token_go_and_an_unlock_opens_a_fresh_one() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::turn_test::alone(tmp.path());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let first = opened(&d).unwrap();
        let cover = format!("/{}/mu/{}", first.token, "0".repeat(24));
        assert_ne!(d.music_art(&cover).err().as_deref(), Some("not open"), "open, the token is this library's");
        // a catalogue's cover: by the same token, of a source there is, with an id that is one
        let record = format!("/{}/mr/archive/an-item", first.token);
        for bad in ["mr/archive", "mr/nobody/x", "mr/archive/../x", "mr/archive/a/b", "mc/archive/a"] { assert!(d.music_art(&format!("/{}/{bad}", first.token)).is_err(), "{bad}"); }
        d.lock(commonty_app_core::lock::Why::Asked);
        assert!(!open().lock().unwrap().contains_key(&(d.dir.clone(), ME.into())), "the lock let the library go");
        assert!(d.music_art(&cover).is_err() && d.unlocked_here().is_err(), "nothing of it is answered while locked");
        assert!(d.music_art(&record).is_err());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        assert_eq!(d.music_art(&cover).err().as_deref(), Some("not open"), "the old token opens nothing");
        let again = opened(&d).unwrap();
        assert_ne!(again.token, first.token);
        assert!(!Arc::ptr_eq(&again.lib, &first.lib), "a fresh library");
        // no longer a member: nothing of it stays open
        revoked();
        assert!(!open().lock().unwrap().contains_key(&(d.dir.clone(), ME.into())));
    }

    // A song is added while a sync holds the storage for as long as it likes: in
    // the library and read at once, and in storage once that is free
    #[cfg(unix)]
    #[test]
    fn a_song_is_added_while_a_sync_holds_the_storage() {
        let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let d = crate::turn_test::alone(tmp.path());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        // longer than what core's saves take whole
        let song = wav(48000, 200, 0.05);
        std::fs::write(src.path().join("tone.wav"), &song).unwrap();
        let lib = RwLock::new(Music::open(&tmp.path().join("m"), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap());
        let sync = crate::turn_test::hold_client(&d);
        let store = Store(&d);
        std::thread::scope(|s| {
            let adds = s.spawn(|| import_files(&lib, &store, &[Picked::at(src.path().join("tone.wav"))], 100, &|_| {}));
            let began = std::time::Instant::now();
            while !adds.is_finished() && began.elapsed().as_secs() < 30 { std::thread::sleep(std::time::Duration::from_millis(20)); }
            let waited = !adds.is_finished();
            let there = || {
                let names = store.list("music/o/").unwrap();
                assert_eq!(names.len(), 1);
                assert!(store.get(&names[0].0).unwrap().ends_with(&song));
            };
            if !waited { there(); }
            drop(sync);
            let done = adds.join().unwrap();
            assert!(!waited, "it waited for the sync");
            assert_eq!((done.added.len(), done.failed.len()), (1, 0), "{done:?}");
            // (the copy of one storage has stays until a box has it too)
            let kept = || std::fs::read_dir(d.dir.join("held/music/files")).unwrap().filter(|f| !f.as_ref().unwrap().file_name().to_string_lossy().contains(".in-")).count();
            while kept() > 0 {
                assert!(began.elapsed().as_secs() < 60, "it did not go into storage");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            there();
        });
    }

    // a person who had folders of these names before the app keeps them as they were
    #[cfg(unix)]
    #[test]
    fn a_persons_own_music_folder_is_left_to_them() {
        let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let d = crate::turn_test::alone(tmp.path());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let theirs = ["music/gone/list", "music/p/party.mp3", "music/p/pl/party", "music/song.mp3", "music/t/notes", "music/t/notes.txt", "projects/house/plan.pdf"];
        let put = |n: &str| d.with_client_mut(|c| { c.put(n, n.as_bytes()).map_err(|e| e.to_string())?; c.save().map_err(|e| e.to_string()) }).unwrap();
        // one is made only once the app has been used
        for n in &theirs[1..] { put(n); }
        let seen = || { let mut v: Vec<String> = d.personal_things().unwrap().into_iter().map(|t| t.name).collect(); v.sort(); v };
        assert_eq!(seen(), theirs[1..]);
        std::fs::write(src.path().join("tone.wav"), wav(8000, 2, 0.05)).unwrap();
        let lib = RwLock::new(Music::open(&tmp.path().join("m"), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap());
        let store = Store(&d);
        let done = import_files(&lib, &store, &[Picked::at(src.path().join("tone.wav"))], 100, &|_| {});
        assert_eq!((done.added.len(), done.failed.len()), (1, 0), "{done:?}");
        put(theirs[0]);
        let standing = |_: &str, _: u64| Standing { role: None, rung: None, rights: Default::default() };
        let mut m = lib.write().unwrap();
        m.refresh(&store, &Mine(&store), &standing, 100).unwrap();
        assert!(d.with_client(|c| Ok(c.list().len())).unwrap() > theirs.len() + 1, "the song is in storage");
        for p in ["music/", "music/p/", "music/gone/", "music/t/"] {
            assert!(store.list(p).unwrap().iter().all(|(n, _)| !theirs.contains(&n.as_str())), "{p}");
        }
        assert_eq!(seen(), theirs, "theirs all listed, the app's own not");
        for n in theirs { assert_eq!(d.with_client(|c| c.get(n).map_err(|e| e.to_string())).unwrap(), n.as_bytes(), "{n} unchanged"); }
    }

    // A file changed, made and deleted, and a record changed, by an app that
    // ends at every step; the change also while a sync has the storage
    #[cfg(unix)]
    #[test]
    fn a_change_is_there_whichever_step_the_app_ends_at() {
        use crate::turn_test::{ended_at_every_step, hold_client};
        crate::register();
        let id = |n: u8| commonty_music_core::names::Personal::playlist(&format!("{n:032x}")).unwrap().as_str().to_string();
        let (one, gone, new) = (id(1), id(2), id(3));
        let shows = |d: &Device| {
            let s = Store(d);
            let all: Vec<String> = s.list("music/").unwrap().into_iter().map(|(n, _)| format!("{n} {}", String::from_utf8(s.get(&n).unwrap()).unwrap())).collect();
            format!("{all:?}")
        };
        let before = |d: &Device| {
            Store(d).put(&one, b"one").unwrap();
            Store(d).put(&gone, b"old").unwrap();
        };
        let newest: commonty_storage::merged::Join = |_, b, _| Some(b.to_vec());
        type Step<'a> = &'a (dyn Fn(&Device) -> Result<(), String> + Sync);
        let changes: [Step; 5] = [
            &|d| Store(d).put(&one, b"two"),
            &|d| { let _sync = hold_client(d); Store(d).put(&one, b"two") },
            &|d| Store(d).put(&new, b"new"),
            &|d| Store(d).delete(&gone),
            &|d| Store(d).update(&one, newest, &mut |_| Ok(Some(b"joined".to_vec()))).map(drop),
        ];
        for change in changes {
            ended_at_every_step(&before, change, &shows);
        }
    }

    // another device's version of a file this one writes whole is never let
    // go unread, a sync under way or not
    #[cfg(unix)]
    #[test]
    fn a_copy_beside_a_file_stays_when_it_is_written() {
        crate::register();
        let (one, other) = (format!("music/t/{}", "1".repeat(32)), format!("music/t/{}", "2".repeat(32)));
        crate::turn_test::a_copy_stays_beside_a_write(&one, &other, &|d, n, b| Store(d).put(n, b), &|d, n| Store(d).get(n));
    }

    // a playlist, a setting or a delete never waits for a sync that has the
    // storage: kept and read back at once, and in storage after
    #[cfg(unix)]
    #[test]
    fn what_a_person_changes_is_kept_while_a_sync_holds_the_storage() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::turn_test::alone(tmp.path());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let s = Store(&d);
        let id = |n: u8| commonty_music_core::names::Personal::playlist(&format!("{n:032x}")).unwrap().as_str().to_string();
        let newest: commonty_storage::merged::Join = |_, b, _| Some(b.to_vec());
        let (list, gone, new) = (id(1), id(2), id(3));
        s.put(&list, b"one").unwrap();
        s.put(&gone, b"old").unwrap();
        let sync = crate::turn_test::hold_client(&d);
        s.update(&list, newest, &mut |was| { assert_eq!(was, Some(&b"one"[..])); Ok(Some(b"two".to_vec())) }).unwrap();
        s.put(&new, b"new").unwrap();
        s.delete(&gone).unwrap();
        let there = || {
            assert_eq!((s.get(&list).unwrap(), s.get(&new).unwrap()), (b"two".to_vec(), b"new".to_vec()));
            assert!(s.get(&gone).is_err());
            assert_eq!(s.get_range(&list, 1, 9).unwrap(), b"wo", "a part of it too, to its end");
            assert!(s.get_range(&gone, 0, 1).is_err());
            assert_eq!(s.list("music/").unwrap().into_iter().map(|l| l.0).collect::<Vec<_>>(), [list.clone(), new.clone()]);
        };
        there();
        drop(sync);
        d.with_client_mut(|c| {
            assert_eq!(c.get(&list).map_err(|e| e.to_string())?, b"two");
            assert!(c.heads_of(&gone).is_empty());
            Ok(())
        })
        .unwrap();
        there();
    }

    #[test]
    fn an_imported_file_is_in_the_library_and_plays_through_the_player() {
        let d = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("03 - The Low Tide Choir - Harbour_Lights.wav"), wav(8000, 2, 0.05)).unwrap();
        std::fs::write(src.path().join("broken.mp3"), b"not music at all, not a bit of it").unwrap();
        let mem = Arc::new(Mem::default());
        let lib = Arc::new(RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap()));
        let files = audio_files(&[src.path().to_path_buf()]);
        let done = import_files(&lib, &*mem, &files, 100, &|_| {});
        // the song is added; the damaged file is named with why, and nothing else is lost
        assert_eq!(done.added.len(), 1, "{done:?}");
        assert_eq!(done.failed.len(), 1);
        assert_eq!(done.failed[0].0, "broken.mp3");
        let v = library_json(&lib.read().unwrap(), "tok");
        assert_eq!(v["songs"].as_array().unwrap().len(), 1);
        // no tags: what its name says, wherever the song is shown or looked for
        assert_eq!((v["songs"][0]["title"].as_str(), v["songs"][0]["artist"].as_str()), (Some("Harbour Lights"), Some("The Low Tide Choir")));
        assert!(own_names(&lib.read().unwrap(), &lib.read().unwrap()).iter().any(|n| n.text == "Harbour Lights"), "suggested by it");
        // the player reads it by range through the same path the app uses
        let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem: mem.clone() });
        let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
        let p = Player::new(Box::new(out), 7).unwrap();
        let refs = vec![TrackRef::new(ME, &done.added[0])];
        let q = LockedQueue::build(&Maker { lib: lib.clone(), backend, offline_only: false, ready: None }, &refs).unwrap();
        p.set_queue(q, 0).unwrap();
        clock.run_ms(500);
        let s = p.status();
        assert!(s.playing && s.position_ms > 0 && s.track.as_ref().is_some_and(|t| t.id == done.added[0]), "{s:?}");
        assert_eq!(status_json(&p, None)["queue"][0], done.added[0].as_str());
        // another library's track is never made into an item
        let other = TrackRef::new("someone", "x");
        let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem });
        assert!(Maker { lib, backend, offline_only: false, ready: None }.item(&other).is_err());
        // a lock drops the queue and its keys
        p.lock_out();
        assert!(p.status().locked && p.status().track.is_none());
    }

    // A song is being fetched from a box that takes its time: what the person presses meanwhile is done at once
    #[test]
    fn a_change_does_not_wait_for_a_song_that_is_being_fetched() {
        struct Slow<'a>(&'a Mem, std::sync::mpsc::Sender<()>, Mutex<std::sync::mpsc::Receiver<()>>);
        impl Blobs for Slow<'_> {
            fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
            fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
            fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
            fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
            fn age(&self) -> Option<i64> { self.0.age() }
            fn get_range(&self, n: &str, at: u64, len: u64) -> Result<Vec<u8>, String> {
                self.1.send(()).unwrap();
                self.2.lock().unwrap().recv().unwrap();
                self.0.get_range(n, at, len)
            }
        }
        let (d, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let bytes = wav(8000, 2, 0.05);
        std::fs::write(src.path().join("a.wav"), &bytes).unwrap();
        let mem = Mem::default();
        let lib = RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap());
        let id = import_files(&lib, &mem, &audio_files(&[src.path().to_path_buf()]), 100, &|_| {}).added.remove(0);
        let ((asked, is_asked), (go, goes)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
        assert!(lib.read().unwrap().track(&id).unwrap().loud.is_some(), "its tags do not say how loud it is: it was measured");
        let slow = Slow(&mem, asked, Mutex::new(goes));
        std::thread::scope(|s| {
            let song = s.spawn(|| read_free(&lib, &slow, |m, b| m.track_range(b, &id, Quality::Original, 0, 1 << 20)));
            is_asked.recv().unwrap();
            let free = lib.try_write().map(|mut m| m.remove(&mem, &id, 200).unwrap()).is_ok();
            go.send(()).unwrap();
            assert!(free, "the library is held while a box is asked");
            assert!(song.join().unwrap().unwrap().0 == bytes);
        });
    }

    // The same album added twice, as when a folder is picked again: each song stands in it once. One put in
    // Trash comes back by adding it, and another version of a song is another song
    #[test]
    fn a_file_added_again_is_the_song_it_is_already() {
        let (d, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(src.path().join("a.wav"), wav(8000, 2, 0.05)).unwrap();
        std::fs::write(src.path().join("b.wav"), wav(8000, 2, 0.09)).unwrap();
        let mem = Mem::default();
        let lib = RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap());
        let add = || { let i = import_files(&lib, &mem, &audio_files(&[src.path().to_path_buf()]), 100, &|_| {}); assert!(i.failed.is_empty(), "{i:?}"); (i.added.len(), i.there) };
        let songs = || lib.read().unwrap().tracks().count();
        assert_eq!((add(), songs()), ((2, 0), 2));
        std::fs::copy(src.path().join("a.wav"), src.path().join("A copy of it.wav")).unwrap();
        assert_eq!((add(), songs()), ((0, 3), 2), "none twice, whatever the file is called");
        std::fs::write(src.path().join("b.wav"), wav(8000, 2, 0.11)).unwrap();
        assert_eq!((add(), songs()), ((1, 2), 3));
        let first = lib.read().unwrap().tracks().find(|t| t.tags().title.as_deref() == Some("a")).unwrap().id.clone();
        lib.write().unwrap().remove(&mem, &first, 200).unwrap();
        add();
        assert_eq!(songs(), 3, "one in Trash is there again");
    }

    // T19: a queue kept whole on this device plays on, within the queue, once
    // Commonty locks; a queue with anything else in it stops and holds no key
    #[test]
    fn a_queue_kept_whole_plays_on_when_locked_and_any_other_stops() {
        use commonty_music_store::CacheAsk;
        let d = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("a.wav"), wav(8000, 8, 0.05)).unwrap();
        std::fs::write(src.path().join("b.wav"), wav(8000, 8, 0.09)).unwrap();
        let mem = Arc::new(Mem::default());
        let lib = Arc::new(RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap()));
        let done = import_files(&lib, &*mem, &audio_files(&[src.path().to_path_buf()]), 100, &|_| {});
        assert_eq!(done.added.len(), 2, "{done:?}");
        let keep = |id: &str| {
            let mut m = lib.write().unwrap();
            let o = m.cache_start(&*mem, id, Quality::Original, 1, 1 << 30, CacheAsk::default()).unwrap().unwrap();
            let mut i = 0;
            while !m.download_part(&*mem, &o, i).unwrap() { i += 1; }
        };
        let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem: mem.clone() });
        let queue = |ids: &[String]| {
            let refs: Vec<TrackRef> = ids.iter().map(|i| TrackRef::new(ME, i)).collect();
            LockedQueue::build(&Maker { lib: lib.clone(), backend: backend.clone(), offline_only: false, ready: None }, &refs).unwrap()
        };
        // both kept: the lock leaves the player playing, with the controls a lock allows
        keep(&done.added[0]);
        keep(&done.added[1]);
        let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
        let p = Player::new(Box::new(out), 7).unwrap();
        p.set_queue(queue(&done.added), 0).unwrap();
        clock.run_ms(300);
        let before = p.status().position_ms;
        lock_player(&p, Some(lib.clone()));
        // storage is gone from here on: the handles read their own parts
        let s = p.status();
        assert!(s.locked && s.playing && s.track.is_some(), "{s:?}");
        clock.run_ms(500);
        assert!(p.status().position_ms > before, "playing on while locked");
        assert!(p.next().is_ok() && p.seek(100).is_ok());
        p.pause();
        assert!(!p.status().playing);
        assert_eq!(p.set_shuffle(true), Err(Refused::Locked));
        assert_eq!(p.set_queue(queue(&done.added), 0).err(), Some(Refused::Locked));
        // another queue, one track of it not kept: the lock drops it
        std::fs::write(src.path().join("c.wav"), wav(8000, 8, 0.2)).unwrap();
        let more = import_files(&lib, &*mem, &[Picked::at(src.path().join("c.wav"))], 100, &|_| {});
        let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
        let q = Player::new(Box::new(out), 7).unwrap();
        q.set_queue(queue(&[done.added[0].clone(), more.added[0].clone()]), 0).unwrap();
        clock.run_ms(100);
        lock_player(&q, Some(lib.clone()));
        let s = q.status();
        assert!(s.locked && s.track.is_none() && !s.playing, "{s:?}");
        // and a lock with no library open drops everything too
        let (out, _clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
        let r = Player::new(Box::new(out), 7).unwrap();
        r.set_queue(queue(&done.added), 0).unwrap();
        lock_player(&r, None);
        assert!(r.status().locked && r.status().track.is_none());
    }

    // files of the web, by ranges, and how many bytes of them were asked for
    #[cfg(unix)]
    fn web(files: Vec<Vec<u8>>) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (n, files) = (sent.clone(), Arc::new(files));
        std::thread::spawn(move || for c in l.incoming().flatten() {
            let (n, files) = (n.clone(), files.clone());
            std::thread::spawn(move || -> std::io::Result<()> {
                let (mut r, mut c) = (BufReader::new(c.try_clone()?), c);
                loop {
                    let (mut line, mut file, mut want) = (String::new(), 0, (0, 0));
                    while r.read_line(&mut line)? > 2 {
                        if let Some(at) = line.strip_prefix("GET /") { file = usize::from(at.starts_with('1')); }
                        if let Some(v) = line.to_lowercase().strip_prefix("range: bytes=") { let (a, b) = v.trim().split_once('-').unwrap(); want = (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()); }
                        line.clear();
                    }
                    if want.1 == 0 { return Ok(()); }
                    let part = &files[file][want.0..=want.1.min(files[file].len() - 1)];
                    n.fetch_add(part.len(), std::sync::atomic::Ordering::SeqCst);
                    write!(c, "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes {}-{}/{}\r\ncontent-length: {}\r\n\r\n", want.0, want.0 + part.len() - 1, files[file].len(), part.len())?;
                    c.write_all(part)?;
                }
            });
        });
        (url, sent)
    }

    // The phone locks, and Commonty with it: a podcast plays on in the pocket, past what was here at the
    // lock, and into the next one. Unlocked, it is known again whose they are, and the one that ended is
    // marked as heard. A song of the person's own server, whose address has their password, stops
    #[cfg(unix)]
    #[test]
    fn a_podcast_plays_on_when_locked_and_its_place_is_kept_and_a_persons_own_server_stops() {
        use crate::music_podcast::{who, Playing as Of, Ready, SPACE};
        use crate::music_remote::{net_of, new_agent, Net, Remote};
        struct Streams(commonty_app_device::sitting::Sitting, Net);
        impl Items for Streams {
            fn item(&self, r: &TrackRef) -> Result<Item, PlayError> {
                crate::music_podcast::item(r, &self.0, &self.1).ok_or_else(|| PlayError::Broken("not ready".into()))
            }
        }
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::turn_test::alone(tmp.path());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let sitting = d.this_sitting().unwrap();
        let files = vec![wav(8000, 200, 0.05), wav(8000, 200, 0.09)];
        let size = files[0].len() as u64;
        let (url, sent) = web(files);
        let agent = new_agent(false);
        let of = |feed: &str, episode: &str| Arc::new(Of { feed: feed.into(), episode: episode.into(), title: episode.into(), seconds: Some(200), mime: Some("audio/wav".into()), ..Default::default() });
        for (i, id) in ["one", "two"].iter().enumerate() { sitting.put(id, of("https://pod.example/feed", id), Arc::new(Remote::listed_here(&format!("{url}/{i}"), size, &agent))); }
        sitting.put("own", of("", "own"), Arc::new(Remote::of_server(&format!("{url}/0?p=secret"), size, &agent).unwrap()));
        let net = Net { up: Arc::new(|| true), ..net_of(&d) };
        let playing = |ids: &[&str]| {
            let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
            let p = Player::new(Box::new(out), 7).unwrap();
            p.set_queue(LockedQueue::build(&Streams(sitting.clone(), net.clone()), &ids.iter().map(|i| TrackRef::new(SPACE, i)).collect::<Vec<_>>()).unwrap(), 0).unwrap();
            soon("it sounds", || { clock.run_ms(50); p.status().position_ms > 500 });
            (p, clock)
        };
        let (own, _clock) = playing(&["one", "own"]);
        let (p, clock) = playing(&["one", "two"]);
        d.lock(commonty_app_core::lock::Why::SystemLocked);
        lock_player(&own, None);
        assert!(own.status().track.is_none() && own.status().locked, "an address with a password is not kept over a lock");
        let before = p.status().position_ms;
        lock_player(&p, None);
        let (s, here) = (p.status(), sent.load(std::sync::atomic::Ordering::SeqCst));
        assert!(s.locked && s.playing && s.position_ms >= before, "{s:?}");
        assert!(here < size as usize, "not all of it was here");
        soon("on into the second", || { clock.run_ms(200); p.status().track.is_some_and(|t| t.id == "two") && p.status().position_ms > 60_000 });
        assert!(sent.load(std::sync::atomic::Ordering::SeqCst) > size as usize + size as usize / 4, "it was fetched while locked");
        assert!(p.seek(100_000).is_ok() && p.previous().is_ok() && p.next().is_ok());
        assert_eq!(p.set_shuffle(true), Err(Refused::Locked));

        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let next = d.this_sitting().unwrap();
        assert!(who("two", &next).is_none());
        // no sitting knows the one that ended: the player's word on it says whose it was
        let heard = crate::music_history::places(&p.listened(), &next);
        crate::music_podcast::back(&next, &p);
        assert_eq!(who("two", &next).unwrap().episode, "two");
        assert!(heard.iter().any(|(e, ms, done)| e.episode == "one" && *done && *ms > 199_000), "{:?}", heard.iter().map(|h| (&h.0.episode, h.1, h.2)).collect::<Vec<_>>());
        // locked out, nothing of it stays
        p.lock_out();
        assert!(p.known().is_empty());
    }

    // the lock screen's controls: the queue's songs in words, and presses that
    // work within it, Commonty locked or not; a dropped queue leaves nothing
    #[test]
    fn the_phones_controls_show_and_work_the_queue_and_nothing_else() {
        use crate::music_phone::{now, press, songs};
        use commonty_music_store::CacheAsk;
        let (d, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (n, a) in [("The Low Tide Choir - Harbour Lights.wav", 0.05), ("Rope.wav", 0.09), ("Unplayed.wav", 0.2)] { std::fs::write(src.path().join(n), wav(8000, 8, a)).unwrap(); }
        let mem = Arc::new(Mem::default());
        let lib = Arc::new(RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap()));
        let done = import_files(&lib, &*mem, &audio_files(&[src.path().to_path_buf()]), 100, &|_| {});
        let id = |title: &str| lib.read().unwrap().tracks().find(|t| text_of(&t.tags()).0 == title).unwrap().id.clone();
        assert_eq!(done.added.len(), 3, "{done:?}");
        let refs = [TrackRef::new(ME, &id("Harbour Lights")), TrackRef::new(ME, &id("Rope"))];
        for r in &refs {
            let mut m = lib.write().unwrap();
            let o = m.cache_start(&*mem, &r.id, Quality::Original, 1, 1 << 30, CacheAsk::default()).unwrap().unwrap();
            let mut i = 0;
            while !m.download_part(&*mem, &o, i).unwrap() { i += 1; }
        }
        // the queue's songs only; one of nobody's library is left out
        let m = lib.read().unwrap();
        let words = |r: &TrackRef| m.track(&r.id).filter(|_| r.space == m.space()).map(song);
        let shown = songs(&words, &[refs[0].clone(), TrackRef::new("someone", "x"), refs[1].clone()], &|_| None);
        assert_eq!(shown.iter().map(|s| (s["title"].as_str().unwrap(), s["artist"].as_str().unwrap())).collect::<Vec<_>>(), [("Harbour Lights", "The Low Tide Choir"), ("Rope", "")]);
        // nothing plays: nothing to show, and a press does nothing
        assert_eq!(now(None), json!({}));
        press(None, "play", 0);
        let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
        let p = Player::new(Box::new(out), 7).unwrap();
        assert_eq!(now(Some(&p)), json!({}));
        let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem });
        p.set_queue(LockedQueue::build(&Maker { lib: lib.clone(), backend, offline_only: false, ready: None }, &refs).unwrap(), 0).unwrap();
        clock.run_ms(300);
        let at = || { let v = now(Some(&p)); (v["id"].as_str().map(str::to_string), v["playing"].as_bool()) };
        let named = |i: usize| shown[i]["id"].as_str().map(str::to_string);
        assert_eq!(at(), (named(0), Some(true)));
        for locked in [false, true] {
            if locked { lock_player(&p, Some(lib.clone())); }
            press(Some(&p), "pause", 0);
            assert_eq!(at().1, Some(false), "locked: {locked}");
            press(Some(&p), "play", 0);
            press(Some(&p), "next", 0);
            assert_eq!(at(), (named(1), Some(true)), "locked: {locked}");
            press(Some(&p), "previous", 0);
            assert_eq!(at().0, named(0), "locked: {locked}");
            press(Some(&p), "seek", 4_000);
            assert!((4_000..5_000).contains(&now(Some(&p))["ms"].as_u64().unwrap()), "locked: {locked}");
            // not a control: no way out of the queue
            press(Some(&p), "clear", 0);
            assert_eq!(at().0, named(0), "locked: {locked}");
        }
        p.lock_out();
        assert_eq!(now(Some(&p)), json!({}));
    }

    // a queue that played out while locked comes back at its first song,
    // paused, built afresh from the library; a song deleted meanwhile is left out
    #[test]
    fn a_queue_played_out_while_locked_comes_back_at_its_first_song() {
        use commonty_music_store::CacheAsk;
        let d = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("a.wav"), wav(8000, 8, 0.05)).unwrap();
        std::fs::write(src.path().join("b.wav"), wav(8000, 8, 0.09)).unwrap();
        let mem = Arc::new(Mem::default());
        let lib = Arc::new(RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap()));
        let done = import_files(&lib, &*mem, &audio_files(&[src.path().to_path_buf()]), 100, &|_| {});
        for id in &done.added {
            let mut m = lib.write().unwrap();
            let o = m.cache_start(&*mem, id, Quality::Original, 1, 1 << 30, CacheAsk::default()).unwrap().unwrap();
            let mut i = 0;
            while !m.download_part(&*mem, &o, i).unwrap() { i += 1; }
        }
        let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem: mem.clone() });
        let refs: Vec<TrackRef> = done.added.iter().map(|i| TrackRef::new(ME, i)).collect();
        let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
        let p = Player::new(Box::new(out), 7).unwrap();
        p.set_queue(LockedQueue::build(&Maker { lib: lib.clone(), backend: backend.clone(), offline_only: false, ready: None }, &refs).unwrap(), 0).unwrap();
        p.next().unwrap();
        // kept at the lock: the second song, its place
        let kept = crate::music_queue::of(&p.snapshot(), 1).unwrap();
        lock_player(&p, Some(lib.clone()));
        for _ in 0..400 {
            clock.run_ms(1000);
            if !p.status().playing { break; }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(p.snapshot().queue.is_empty(), "played out while locked, the queue is let go");
        p.unlock(&Maker { lib: lib.clone(), backend: Arc::new(NoStorage), offline_only: true, ready: None });
        let from_start = p.take_played_out();
        assert!(from_start && !p.take_played_out(), "said once");
        let l = lib.read().unwrap();
        let state = crate::music_queue::state(&kept, &|t| l.track(&t.id).is_some(), from_start).unwrap();
        drop(l);
        restore_into(&p, &lib, backend.clone(), &state);
        let s = p.snapshot();
        assert_eq!((s.queue.clone(), s.at, s.position_ms, s.playing), (refs.clone(), 0, 0, false), "back at its first song, paused");
        // a song gone meanwhile is left out quietly
        let l = lib.read().unwrap();
        let gone = refs[0].id.clone();
        let state = crate::music_queue::state(&kept, &|t| t.id != gone && l.track(&t.id).is_some(), false).unwrap();
        assert_eq!(state.queue, vec![refs[1].clone()]);
    }

    // a library of two songs kept whole, its maker's backend and their refs
    #[cfg(all(test, unix))]
    fn two_songs() -> (tempfile::TempDir, Arc<RwLock<Music>>, Arc<dyn Backend>, Vec<TrackRef>) {
        use commonty_music_store::CacheAsk;
        let lib_dir = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("a.wav"), wav(8000, 8, 0.05)).unwrap();
        std::fs::write(src.path().join("b.wav"), wav(8000, 8, 0.09)).unwrap();
        let mem = Arc::new(Mem::default());
        let lib = Arc::new(RwLock::new(Music::open(lib_dir.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap()));
        let done = import_files(&lib, &*mem, &audio_files(&[src.path().to_path_buf()]), 100, &|_| {});
        for id in &done.added {
            let mut m = lib.write().unwrap();
            let o = m.cache_start(&*mem, id, Quality::Original, 1, 1 << 30, CacheAsk::default()).unwrap().unwrap();
            let mut i = 0;
            while !m.download_part(&*mem, &o, i).unwrap() { i += 1; }
        }
        let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem });
        let refs = done.added.iter().map(|i| TrackRef::new(ME, i)).collect();
        (lib_dir, lib, backend, refs)
    }

    #[cfg(all(test, unix))]
    fn null_player(d: &Device) -> Arc<Player> {
        player_from(d, || Ok(Box::new(NullOutput::new(OutFormat { rate: 8000, channels: 2 }).0) as Box<dyn commonty_music_play::Output>)).unwrap()
    }

    // the queue as it stood in the last moment before a computer's lock
    // (lock_after, the window's hand-over) is there after the unlock, and the
    // lock ends within its limit
    #[cfg(unix)]
    #[test]
    fn the_queue_at_a_computers_lock_is_there_after_the_unlock() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::turn_test::alone(tmp.path());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let (_dir, lib, backend, refs) = two_songs();
        *player_slot().lock().unwrap() = None;
        let p = null_player(&d);
        p.set_queue(LockedQueue::build(&Maker { lib: lib.clone(), backend, offline_only: false, ready: None }, &refs).unwrap(), 1).unwrap();
        p.pause();
        let before = crate::music_queue::of(&p.snapshot(), 1).unwrap();
        let sitting = d.sitting().unwrap();
        let began = std::time::Instant::now();
        d.lock_after(sitting, commonty_app_core::lock::Why::SystemLocked, || true);
        assert!(began.elapsed() < commonty_app_device::hooks::LOCK_WAIT, "the lock took {:?}", began.elapsed());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let kept = crate::music_queue::read(&d).expect("kept at the lock");
        assert_eq!((kept.tracks, kept.index, kept.position_ms), (before.tracks, before.index, before.position_ms));
        *player_slot().lock().unwrap() = None;
    }

    /// Songs of the account's own on `d` queued and stopped part way, as a
    /// person leaves them; the queue as the player then shows it
    #[cfg(unix)]
    pub(crate) fn leaves_a_queue(d: &Arc<Device>, songs: &std::path::Path) -> commonty_music_play::State {
        for (n, name) in ["a", "b", "c"].iter().enumerate() {
            std::fs::write(songs.join(format!("{name}.wav")), wav(8000, 20, 0.05 + n as f64 / 50.0)).unwrap();
        }
        d.music_import_picked(vec![songs.to_path_buf()], &Value::Null).unwrap();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while d.music_import_state()["running"] == true {
            assert!(std::time::Instant::now() < end, "the songs are not in");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let (lib, backend) = library_on(d);
        let ids: Vec<TrackRef> = d.music_library(&json!({ "do": "open" })).unwrap()["songs"].as_array().unwrap().iter()
            .map(|s| TrackRef::new(ME, s["id"].as_str().unwrap())).collect();
        *player_slot().lock().unwrap() = None;
        let p = null_player(d);
        p.set_queue(LockedQueue::build(&Maker { lib, backend, offline_only: false, ready: None }, &ids).unwrap(), 1).unwrap();
        p.set_repeat(Repeat::All).unwrap();
        p.seek(7_000).unwrap();
        p.pause();
        save_queue_state(d, &d.this_sitting().unwrap(), crate::music_queue::EVERY_MS);
        p.snapshot()
    }

    /// The queue Music shows on `d` when it is opened there
    #[cfg(unix)]
    pub(crate) fn queue_on_opening(d: &Arc<Device>) -> commonty_music_play::State {
        *player_slot().lock().unwrap() = None;
        d.music_library(&json!({ "do": "refresh" })).unwrap();
        let (lib, backend) = library_on(d);
        restore_queue(d, &d.this_sitting().unwrap(), &lib, backend, &|| Ok(null_player(d)), &|| {});
        let shown = player_slot().lock().unwrap().take().map(|p| p.snapshot());
        shown.expect("no queue is shown")
    }

    #[cfg(unix)]
    fn library_on(d: &Arc<Device>) -> (Arc<RwLock<Music>>, Arc<dyn Backend>) {
        struct Of(Arc<Device>, Arc<RwLock<Music>>);
        impl Backend for Of {
            fn range(&self, track: &str, q: Quality, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
                self.1.read().unwrap().track_range(&Store(&self.0), track, q, start, len)
            }
        }
        let lib = opened(d).unwrap().lib;
        (lib.clone(), Arc::new(Of(d.clone(), lib)))
    }

    // a player that plays keeps its queue: another device's kept queue never
    // goes into it
    #[cfg(unix)]
    #[test]
    fn a_player_that_plays_keeps_its_own_queue() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::turn_test::alone(tmp.path());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let (_dir, lib, backend, refs) = two_songs();
        let elsewhere = commonty_music_store::mine::Queue { tracks: vec![refs[1].clone()], index: 0, position_ms: 0, shuffle: false, repeat: Default::default(), changed: 99, device: String::new() };
        crate::music_queue::write(&d, &elsewhere).unwrap();
        *player_slot().lock().unwrap() = None;
        let p = null_player(&d);
        p.set_queue(LockedQueue::build(&Maker { lib: lib.clone(), backend: backend.clone(), offline_only: false, ready: None }, &refs).unwrap(), 0).unwrap();
        let sitting = d.this_sitting().unwrap();
        restore_queue(&d, &sitting, &lib, backend, &|| Ok(p.clone()), &|| {});
        assert_eq!(p.snapshot().queue, refs, "its own queue, not the kept one");
        *player_slot().lock().unwrap() = None;
    }

    // a device unlocked in `dir` and a player in the slot, its first song
    // playing as time passes until the clock's thread is told to stop
    #[cfg(unix)]
    struct Playing { d: crate::turn_test::Alone<Device>, sitting: commonty_app_device::sitting::Sitting, p: Arc<Player>, clock: Arc<commonty_music_play::NullClock>, refs: Vec<TrackRef>, _dir: tempfile::TempDir }
    #[cfg(unix)]
    fn plays_in(dir: &std::path::Path) -> Playing {
        crate::register();
        let d = crate::turn_test::alone(dir);
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let (lib_dir, lib, backend, refs) = two_songs();
        *player_slot().lock().unwrap() = None;
        let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
        let p = player_from(&d, || Ok(Box::new(out) as Box<dyn commonty_music_play::Output>)).unwrap();
        p.set_queue(LockedQueue::build(&Maker { lib, backend, offline_only: false, ready: None }, &refs).unwrap(), 0).unwrap();
        p.play().unwrap();
        let sitting = d.this_sitting().unwrap();
        Playing { d, sitting, p, clock: Arc::new(clock), refs, _dir: lib_dir }
    }

    #[cfg(unix)]
    fn soon(what: &str, f: impl Fn() -> bool) {
        let began = std::time::Instant::now();
        while !f() {
            assert!(began.elapsed() < std::time::Duration::from_secs(20), "never: {what}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    // the app killed in the middle of a song, no page of Music's open: the
    // queue and its place are there at the next start. The process is a real
    // one (this test again, told by KILLED) and ends by SIGKILL
    #[cfg(unix)]
    #[test]
    fn killed_in_the_middle_of_a_song_the_queue_and_its_place_come_back() {
        use crate::music_queue::{EVERY_MS, LOOK_MS};
        const _: () = assert!(EVERY_MS + LOOK_MS <= 15_000);
        const KILLED: &str = "MUSIC_TEST_KILLED_IN";
        const EVERY: u64 = 300;
        const LOOK: u64 = 50;
        if let Some(dir) = std::env::var_os(KILLED) {
            let dir = std::path::PathBuf::from(dir);
            let w = plays_in(&dir);
            // what a call of the page does, once
            save_queue_state(&w.d, &w.sitting, EVERY);
            keep_while_playing(&w.sitting, LOOK, EVERY);
            loop {
                w.clock.run_ms(20);
                std::thread::sleep(std::time::Duration::from_millis(20));
                std::fs::write(dir.join("at.new"), w.p.snapshot().position_ms.to_string()).unwrap();
                std::fs::rename(dir.join("at.new"), dir.join("at")).unwrap();
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let mut app = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "music::tests::killed_in_the_middle_of_a_song_the_queue_and_its_place_come_back"])
            .env(KILLED, tmp.path())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let at = || std::fs::read_to_string(tmp.path().join("at")).ok().and_then(|t| t.parse::<u64>().ok()).unwrap_or(0);
        soon("two seconds of the song played", || at() >= 2_000);
        app.kill().unwrap();
        app.wait().unwrap();
        let ended = at();
        let d = crate::turn_test::again(tmp.path());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let q = crate::music_queue::read(&d).expect("the queue is there");
        assert_eq!((q.tracks.len(), q.index), (2, 0));
        // a second more for a machine that is busy with others
        let behind = ended.saturating_sub(q.position_ms);
        assert!(q.position_ms > 0 && behind <= EVERY + LOOK + 1_000, "ended at {ended} ms, kept {} ms", q.position_ms);
    }

    // while a song simply plays nothing is saved to go up; a song change and
    // a pause are, with no page of Music's open
    #[cfg(unix)]
    #[test]
    fn a_song_that_plays_sends_nothing_a_song_change_and_a_pause_do() {
        let tmp = tempfile::tempdir().unwrap();
        let w = plays_in(tmp.path());
        let saves = || w.d.saves("music");
        let saved = || saves().read(crate::music_queue::NAME).unwrap().map(|t| t.stamp);
        let here = || saves().read_here(crate::music_queue::NAME).unwrap().map(|b| serde_json::from_slice::<commonty_music_store::mine::Queue>(&b).unwrap().position_ms);
        save_queue_state(&w.d, &w.sitting, 30);
        soon("saved as the song begins", || saved().is_some());
        let first = saved();
        keep_while_playing(&w.sitting, 10, 30);
        for _ in 0..5 {
            let before = here();
            w.clock.run_ms(200);
            soon("the place kept here", || here() > before);
        }
        assert_eq!(saved(), first, "went up while the song played");
        w.p.next().unwrap();
        soon("the song change saved", || saved() != first && crate::music_queue::read(&w.d).is_some_and(|q| q.index == 1));
        let second = saved();
        w.p.pause();
        soon("the pause saved", || saved() != second);
        assert_eq!(w.p.snapshot().queue, w.refs);
        *player_slot().lock().unwrap() = None;
    }

    // the app closes in the middle of a song: the place is among what goes up
    #[cfg(unix)]
    #[test]
    fn as_the_app_closes_the_place_is_saved_to_go_up() {
        let tmp = tempfile::tempdir().unwrap();
        let w = plays_in(tmp.path());
        w.clock.run_ms(700);
        let at = w.p.snapshot().position_ms;
        assert!(at > 0);
        w.d.send_before_close(std::time::Duration::from_secs(5));
        assert_eq!(w.d.saves("music").read_here(crate::music_queue::NAME).unwrap(), None);
        soon("saved", || crate::music_queue::read(&w.d).is_some_and(|q| (q.index, q.position_ms) == (0, at)));
        *player_slot().lock().unwrap() = None;
    }

    // a lock while the queue comes back, between its read and its install:
    // the player holds nothing of it; after the unlock it comes back as ever
    #[cfg(unix)]
    #[test]
    fn a_lock_while_the_queue_comes_back_leaves_nothing_in_the_player() {
        use commonty_music_store::CacheAsk;
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::turn_test::alone(tmp.path());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        let lib_dir = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("a.wav"), wav(8000, 8, 0.05)).unwrap();
        std::fs::write(src.path().join("b.wav"), wav(8000, 8, 0.09)).unwrap();
        let mem = Arc::new(Mem::default());
        let lib = Arc::new(RwLock::new(Music::open(lib_dir.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap()));
        let done = import_files(&lib, &*mem, &audio_files(&[src.path().to_path_buf()]), 100, &|_| {});
        for id in &done.added {
            let mut m = lib.write().unwrap();
            let o = m.cache_start(&*mem, id, Quality::Original, 1, 1 << 30, CacheAsk::default()).unwrap().unwrap();
            let mut i = 0;
            while !m.download_part(&*mem, &o, i).unwrap() { i += 1; }
        }
        let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem: mem.clone() });
        let refs: Vec<TrackRef> = done.added.iter().map(|i| TrackRef::new(ME, i)).collect();
        let q = commonty_music_store::mine::Queue { tracks: refs.clone(), index: 1, position_ms: 0, shuffle: false, repeat: Default::default(), changed: 1, device: String::new() };
        crate::music_queue::write(&d, &q).unwrap();
        *player_slot().lock().unwrap() = None;
        let make = || player_from(&d, || Ok(Box::new(NullOutput::new(OutFormat { rate: 8000, channels: 2 }).0) as Box<dyn commonty_music_play::Output>));
        let sitting = d.this_sitting().unwrap();
        let (reached, seen) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|scope| {
            let (dr, sr, lr, mr, b) = (&d, &sitting, &lib, &make, backend.clone());
            let restoring = scope.spawn(move || restore_queue(dr, sr, lr, b, mr, &|| { reached.send(()).unwrap(); wait.recv().unwrap(); }));
            seen.recv().unwrap();
            d.lock(commonty_app_core::lock::Why::Asked);
            go.send(()).unwrap();
            restoring.join().unwrap();
        });
        let p = player_slot().lock().unwrap().clone();
        assert!(p.as_ref().is_none_or(|p| p.snapshot().queue.is_empty() && p.status().locked), "the player holds nothing after the lock");
        // unlocked again: the queue comes back as it was kept
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        if let Some(p) = &p { p.unlock(&Maker { lib: lib.clone(), backend: Arc::new(NoStorage), offline_only: true, ready: None }); }
        let sitting = d.this_sitting().unwrap();
        restore_queue(&d, &sitting, &lib, backend.clone(), &make, &|| {});
        let s = player_slot().lock().unwrap().as_ref().unwrap().snapshot();
        assert_eq!((s.queue.clone(), s.at, s.playing), (refs, 1, false));
        *player_slot().lock().unwrap() = None;
    }

    #[test]
    fn a_pasted_playlist_is_matched_to_the_library_and_saved_with_what_the_person_kept() {
        let d = tempfile::tempdir().unwrap();
        let mem = Mem::default();
        let mut lib = Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap();
        let mut add = |title: &str, artist: &str, seed: u8| {
            let read = tags::Read {
                container: tags::Container::Flac, codec: tags::Codec::Flac, rate: 44100, channels: 2, depth: Some(16), length_ms: Some(180_000),
                bitrate: None, delay: 0, padding: 0, pictures: vec![], lyrics: Default::default(),
                tags: Tags { title: Some(title.into()), artists: vec![artist.into()], album: Some("Night Ferry".into()), ..Default::default() },
            };
            let audio = vec![seed; 4000];
            let open = || -> std::io::Result<Box<dyn Read>> { Ok(Box::new(Cursor::new(audio.clone()))) };
            lib.add_file(&mem, &open, &read, Tags::default(), None, 100).unwrap()
        };
        let (a, b) = (add("Harbour Lights", "The Low Tide Choir", 1), add("Rope and Rail", "The Low Tide Choir", 2));
        let r = read_playlist(&lib, "The Low Tide Choir - Harbour Lights\nSomebody - A Song Nobody Has\nlow tide choir - harbour lights (remastered)\n").unwrap();
        let lines = r["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!((lines[0]["match"]["id"].as_str(), lines[0]["match"]["how"].as_str(), lines[0]["match"]["sure"].as_u64()), (Some(a.as_str()), Some("exact"), Some(950)));
        assert!(lines[1]["match"].is_null(), "an unmatched line stays unmatched: {r}");
        assert_eq!(lines[2]["match"]["id"], a.as_str());
        // saving keeps what the person chose, drops an id the library does not have, and needs a name
        let mine = Mine(&mem);
        let saved = save_playlist(&mut lib, &mine, " Sunday ", &[a.as_str(), "nope"], &Families::new(), 200).unwrap();
        assert_eq!(saved["songs"], 1);
        let p = lib.playlists().next().unwrap().clone();
        assert_eq!((p.name.as_str(), p.tracks.len()), ("Sunday", 1));
        assert!(save_playlist(&mut lib, &mine, "  ", &[a.as_str()], &Families::new(), 200).is_err());
        assert!(read_playlist(&lib, "").is_err());

        // what `+` and a playlist's own page do, each the newest word even within one second
        let id = p.id.clone();
        let mut does = |v: Value| change_playlists(&mut lib, &mine, &v, &Families::new(), 200);
        does(json!({ "op": "add", "id": id, "tracks": [b, a, "nope"] })).unwrap();
        does(json!({ "op": "rename", "id": id, "name": " Monday " })).unwrap();
        let quiet = does(json!({ "op": "newFolder", "name": "Quiet" })).unwrap()["id"].clone();
        does(json!({ "op": "new", "name": "Empty", "folder": quiet })).unwrap();
        does(json!({ "op": "place", "id": id, "folder": quiet })).unwrap();
        // a song is taken by its place; the list changed on another device meanwhile, it is
        // the same song that goes, not the one now there, and one already gone is no error
        does(json!({ "op": "take", "id": id, "at": 2, "song": b })).unwrap();
        does(json!({ "op": "take", "id": id, "at": 1, "song": b })).unwrap();
        // and moved: by its place, or where the list changed, the same song nearest to it
        let order = |does: &mut dyn FnMut(Value) -> Result<Value, String>, at: usize, to: usize, song: &str| { does(json!({ "op": "move", "id": id, "at": at, "to": to, "song": song })).unwrap(); };
        order(&mut does, 7, 0, &a);
        order(&mut does, 0, 9, &a);
        order(&mut does, 0, 1, "nope");
        // and a folder removed there meanwhile: the playlist is made outside it
        does(json!({ "op": "new", "name": "Outside", "folder": "none" })).unwrap();
        for bad in [json!({ "op": "new", "name": " " }), json!({ "op": "add", "id": "none", "tracks": [] }), json!({ "op": "removeFolder", "id": id }), json!({ "op": "take", "id": "none", "at": 0, "song": a }), json!({ "op": "take", "id": id, "song": a }), json!({})] { assert!(does(bad.clone()).is_err(), "{bad}"); }
        let look = |lib: &Music| { let v = library_json(lib, "t"); (v["playlists"].as_array().unwrap().iter().map(|p| (p["name"].as_str().unwrap().to_string(), p["tracks"].as_array().unwrap().len(), p["folder"].clone())).collect::<Vec<_>>(), v["folders"].as_array().unwrap().len()) };
        let (lists, folders) = look(&lib);
        assert!(lists.contains(&("Monday".into(), 2, quiet.clone())) && lists.contains(&("Empty".into(), 0, quiet.clone())) && lists.contains(&("Outside".into(), 0, Value::Null)), "{lists:?}");
        assert_eq!(folders, 1);
        // a folder removed leaves its playlists; a playlist removed takes no more songs
        change_playlists(&mut lib, &mine, &json!({ "op": "removeFolder", "id": quiet }), &Families::new(), 200).unwrap();
        let (lists, folders) = look(&lib);
        assert!(folders == 0 && lists.contains(&("Monday".into(), 2, Value::Null)), "{lists:?}");
        change_playlists(&mut lib, &mine, &json!({ "op": "remove", "id": id }), &Families::new(), 200).unwrap();
        assert!(look(&lib).0.iter().all(|p| p.0 != "Monday"));
        assert!(change_playlists(&mut lib, &mine, &json!({ "op": "add", "id": id, "tracks": [a] }), &Families::new(), 200).is_err());
        assert!(lib.track(&b).is_some(), "its songs stay in the library");
    }

    // a song of a catalogue's record in a playlist: beside the person's own, drawn, moved, taken out
    // and made ready to play with the catalogue asked nothing
    #[test]
    fn a_catalogues_songs_stand_in_a_playlist_and_play_from_it() {
        use crate::catalogue::{keep::Keep, shelf::Shelf, sources, tests::Table};
        use crate::music_podcast::Ready as _;
        let (d, mem) = (tempfile::tempdir().unwrap(), Mem::default());
        let lib = RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap());
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("own.wav"), wav(8000, 1, 0.2)).unwrap();
        let own = import_files(&lib, &mem, &audio_files(&[src.path().to_path_buf()]), 100, &|_| {}).added.remove(0);
        let said = json!({ "metadata": { "identifier": "gd77", "title": "Barton Hall", "creator": "The Low Tide Choir", "licenseurl": "https://creativecommons.org/licenses/by/4.0/" },
            "files": [{ "name": "side a/one.mp3", "title": "One", "format": "VBR MP3", "size": "4000", "length": "61.5" }, { "name": "two.mp3", "title": "Two", "format": "VBR MP3", "size": "5000", "length": "75" }] });
        let table = Arc::new(Table::new([("gd77", said.to_string())]));
        let shelf = Shelf::new(Keep::new(d.path().join("catalogue"), [3; 32]), sources(), Box::new(table.clone()), Box::new(|| 1_000));
        let songs = shelf.album("archive", "gd77", false).unwrap()["songs"].as_array().unwrap().iter().map(|s| format!("archive/gd77/{}", s["id"].as_str().unwrap())).collect::<Vec<_>>();
        assert!(songs.len() == 2 && songs.iter().any(|s| s.ends_with("side a/one.mp3")), "{songs:?}");
        let asked = table.asked().len();
        let mine = Mine(&mem);
        let all = json!([songs[0], own, songs[1], songs[0]]);
        let free = free_songs(&all, &lib, &shelf, 5).unwrap();
        let mut m = lib.write().unwrap();
        m.keep_free(&mine, free).unwrap();
        let id = change_playlists(&mut m, &mine, &json!({ "op": "new", "name": "Evening", "tracks": all }), &Families::new(), 10).unwrap()["id"].clone();
        let drawn = library_json(&m, "t");
        assert_eq!(drawn["playlists"][0]["tracks"], all, "each at its place, one twice");
        assert_eq!(drawn["free"].as_array().unwrap().len(), 2);
        let one = drawn["free"].as_array().unwrap().iter().find(|f| f["id"] == *songs[0]).unwrap();
        assert_eq!((one["album"].as_str(), one["artist"].as_str(), one["record"]["id"].as_str()), (Some("Barton Hall"), Some("The Low Tide Choir"), Some("gd77")));
        // the second of the two alike is the one taken out
        change_playlists(&mut m, &mine, &json!({ "op": "take", "id": id, "at": 3, "song": songs[0] }), &Families::new(), 20).unwrap();
        assert_eq!(library_json(&m, "t")["playlists"][0]["tracks"], json!([songs[0], own, songs[1]]));
        // one that is nowhere is not put in
        change_playlists(&mut m, &mine, &json!({ "op": "add", "id": id, "tracks": ["archive/none/x.mp3"] }), &Families::new(), 30).unwrap();
        assert_eq!(m.playlist(id.as_str().unwrap()).unwrap().tracks.len(), 3);
        drop(m);
        let kept = crate::music_podcast::tests::Kept::default();
        let ids = [songs[0].as_str(), &own, &songs[1]];
        let (refs, began) = to_play(&ids, 0, &lib, &Families::new(), &shelf, &kept).unwrap();
        assert_eq!(refs.iter().map(|r| r.space.as_str()).collect::<Vec<_>>(), ["podcast", ME, "podcast"]);
        assert_eq!(began.unwrap().title, "Barton Hall");
        let look = crate::music_podcast::look(&kept.get(&refs[0].id).unwrap().0);
        assert_eq!(format!("archive/gd77/{}", look["record"]["song"].as_str().unwrap()), songs[0], "the row that plays is the one lit");
        assert!(to_play(&ids, 1, &lib, &Families::new(), &shelf, &kept).unwrap().1.is_none());
        assert_eq!(table.asked().len(), asked, "nobody was asked for any of it");
        // what was listened to of them, half of it or more, is the person's: a catalogue's song by its
        // name, for a list of the most played that asks nobody. An episode is none of it
        let heard = |at_ms: u64, r: &TrackRef, secs: u32| commonty_music_play::Listened { track: r.clone(), at_ms, secs, length_ms: None, to_ms: 0, of: Default::default() };
        let own_ref = TrackRef::new(ME, &own);
        let all = vec![heard(10_000, &refs[0], 40), heard(60_000, &refs[2], 20), heard(90_000, &refs[0], 61), commonty_music_play::Listened { length_ms: Some(1_500), ..heard(200_000, &own_ref, 1) }, heard(300_000, &TrackRef::new("podcast", &"e".repeat(32)), 900)];
        crate::music_history::heard(&lib, &mine, &shelf, all, &kept).unwrap();
        let m = lib.read().unwrap();
        let l = crate::music_history::listening(&m, 0, i64::MAX, &|_| None);
        assert_eq!((&l["plays"], &l["tracks"], &l["artists"], &l["albums"]), (&json!(3), &json!([[songs[0], 2], [own, 1]]), &json!([["The Low Tide Choir", 2]]), &json!([["Barton Hall", 2]])));
        assert_eq!((l["songs"][0]["title"].as_str(), l["first"].as_i64()), (Some("One"), Some(10)));
        assert_eq!(crate::music_history::listening(&m, 11, 90, &|_| None)["plays"], 0, "of that time alone");
        assert_eq!(library_json(&m, "t")["listened"], true);
        assert_eq!(crate::music_history::times(&m, &[own_ref, listed(&songs[0], &Families::new())]).as_object().unwrap().len(), 2);
        drop(m);
        assert_eq!(table.asked().len(), asked, "nobody was asked for any of it");
        // a long list is made ready at once
        let long: Vec<&str> = (0..1000).map(|i| songs[i % 2].as_str()).collect();
        let t = std::time::Instant::now();
        to_play(&long, 0, &lib, &Families::new(), &shelf, &crate::music_podcast::tests::Kept::default()).unwrap();
        assert!(t.elapsed().as_millis() < 1000, "{} ms", t.elapsed().as_millis());
    }

    // from the press to the first sound, for a song of one's own: the queue made, the
    // player given it, the first sample out. (The IPC call and the sound device's own
    // start are not in it; the device is opened once, when the player is made.)
    #[test]
    fn a_song_of_ones_own_gives_sound_within_a_tenth_of_a_second() {
        let d = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("long.wav"), wav(44_100, 40, 0.05)).unwrap();
        let mem = Arc::new(Mem::default());
        let lib = Arc::new(RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap()));
        let done = import_files(&lib, &*mem, &audio_files(&[src.path().to_path_buf()]), 100, &|_| {});
        assert_eq!(done.added.len(), 1, "{done:?}");
        let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem });
        let (out, clock) = NullOutput::new(OutFormat { rate: 44_100, channels: 2 });
        let p = Player::new(Box::new(out), 7).unwrap();
        let refs = vec![TrackRef::new(ME, &done.added[0])];
        let mut best = u128::MAX;
        for _ in 0..3 {
            let t0 = std::time::Instant::now();
            let q = LockedQueue::build(&Maker { lib: lib.clone(), backend: backend.clone(), offline_only: false, ready: None }, &refs).unwrap();
            let built = t0.elapsed();
            p.set_queue(q, 0).unwrap();
            let first = loop {
                let got = clock.take(441);
                if got.iter().any(|s| s.abs() > 0.0) { break t0.elapsed(); }
                assert!(t0.elapsed().as_secs() < 5, "no sound");
            };
            eprintln!("own song: queue built in {} ms, first sound after {} ms", built.as_millis(), first.as_millis());
            best = best.min(first.as_millis());
        }
        assert!(best < 100, "first sound after {best} ms");
    }

    // storage that does not answer a listing until it is let (or for twenty seconds)
    struct Held<'a> { inner: &'a Mem, asked: std::sync::atomic::AtomicBool, release: std::sync::atomic::AtomicBool }
    impl Blobs for Held<'_> {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.inner.get(n) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.inner.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.inner.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
            use std::sync::atomic::Ordering::SeqCst;
            self.asked.store(true, SeqCst);
            let t = std::time::Instant::now();
            while !self.release.load(SeqCst) && t.elapsed() < std::time::Duration::from_secs(20) { std::thread::sleep(std::time::Duration::from_millis(5)); }
            self.inner.list(p)
        }
        fn age(&self) -> Option<i64> { Some(0) }
    }

    // A refresh that storage never answers holds nothing: the library opens, is played from, changed and saved meanwhile
    #[test]
    fn a_refresh_that_storage_does_not_answer_never_holds_the_library() {
        use std::sync::atomic::Ordering::SeqCst;
        let d = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("tone.wav"), wav(8000, 2, 0.05)).unwrap();
        let mem = Arc::new(Mem::default());
        let lib = Arc::new(RwLock::new(Music::open(d.path(), [1; 32], [2; 32], [3; 32], ME, Whose::Personal(ME.into()), ME).unwrap()));
        let done = import_files(&lib, &*mem, &audio_files(&[src.path().to_path_buf()]), 100, &|_| {});
        assert_eq!(done.added.len(), 1, "{done:?}");
        let stuck = Held { inner: &mem, asked: false.into(), release: false.into() };
        let within = |what: &str, f: &dyn Fn() -> bool| {
            let t = std::time::Instant::now();
            while t.elapsed() < std::time::Duration::from_secs(2) { if f() { return true; } std::thread::sleep(std::time::Duration::from_millis(5)); }
            eprintln!("not within 2 s: {what}");
            false
        };
        std::thread::scope(|s| {
            let refresh = s.spawn(|| refresh_library(&lib, &stuck, &Mine(&stuck), 200));
            assert!(within("the refresh asked storage", &|| stuck.asked.load(SeqCst)));
            // opened
            assert!(within("the library is opened", &|| lib.try_read().is_ok_and(|m| library_json(&m, "tok")["songs"].as_array().unwrap().len() == 1)));
            // played from
            let backend: Arc<dyn Backend> = Arc::new(Through { lib: lib.clone(), mem: mem.clone() });
            let (out, clock) = NullOutput::new(OutFormat { rate: 8000, channels: 2 });
            let p = Player::new(Box::new(out), 7).unwrap();
            let refs = vec![TrackRef::new(ME, &done.added[0])];
            let q = LockedQueue::build(&Maker { lib: lib.clone(), backend, offline_only: false, ready: None }, &refs).unwrap();
            p.set_queue(q, 0).unwrap();
            clock.run_ms(200);
            assert!(p.status().position_ms > 0);
            // changed and saved
            assert!(within("a change is made and saved", &|| lib.try_write().is_ok_and(|mut m| m.remove(&*mem, &done.added[0], 300).is_ok())));
            stuck.release.store(true, SeqCst);
            refresh.join().unwrap().unwrap();
        });
        // and what the refresh read, taken in over the change, left it as it was
        assert_eq!(library_json(&lib.read().unwrap(), "tok")["trash"], 1);
        assert_eq!(trash_json(&lib.read().unwrap())["songs"][0]["id"], done.added[0].as_str());
        lib.write().unwrap().restore(&*mem, &done.added[0]).unwrap();
        assert_eq!(trash_json(&lib.read().unwrap()), json!({ "songs": [] }));
        assert!(lib.read().unwrap().tracks().any(|t| t.id == done.added[0]), "put back, it is in the music again");
    }
}
