//! Photos in the app (docs/design/photos.md): the library over the account's
//! personal storage (commonty-photos-store), the `photos` command for the
//! window, and the `photo:` scheme the window's <img> and <video> read
//! pictures from: memory, the recent cache within the person's cap
//! (Settings, Keep recently viewed), else the boxes, read with no client
//! held. The device keeps no copy of the library. The page never holds a
//! key; it only names a picture by its entry's random id.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use commonty_app_device::device::Device;
use commonty_shared_take::picked::Picked;
use commonty_photos_core::{index, library::View, pack::Size};
use commonty_photos_store::library::{self as store, Opener, Upload};
use commonty_photos_store::{joined, Added, Blobs, Photos};
use commonty_storage::merged;
use serde_json::{json, Value};
use crate::{photos_dates, photos_draft, photos_live};
use crate::photos_search;
use crate::{photos_many, photos_undo};
use crate::photos_days as days;
use crate::photos_fit::Fitted;
use crate::photos_glance::Glances;
use crate::photos_look::Looks;
use crate::photos_parts::OfParts;
use crate::photos_zoom::Zoomed;
#[cfg(not(target_os = "android"))]
use std::path::PathBuf;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_photos_store::Shared;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Mutex};

// the hidden folder stays open this long after the device's own check, and
// closes when the device locks
const HIDDEN_OPEN: u64 = 300;
#[derive(Default)]
struct HiddenUntil(u64);
impl OfSitting for HiddenUntil {
    const APP: &'static str = "photos";
}

// the open library, dropped when the device locks,
// with the token picture addresses carry: new each time the library opens,
// so a lock makes every address the window's cache holds useless; and the
// pictures fitted to the viewer (photos_fit.rs), gone with it. Pictures and
// queries read the library together; only changes wait for each other, and
// nothing for a refresh
#[derive(Clone)]
struct Opened {
    lib: Arc<Shared>,
    token: String,
    fitted: Arc<Fitted>,
    // albums deleted in this sitting, so a delete can be taken back
    deleted: Arc<Mutex<Deleted>>,
    // the one photo zoomed into, its original decoded (render's Deep)
    deep: Arc<Zoomed<commonty_photos_render::Deep>>,
    // those being compared, theirs (photos_compare.rs)
    compared: Arc<crate::photos_compare::Compared>,
    // a pass looking at them for memories (photos_memories.rs)
    looking: Arc<crate::photos_memories::Looking>,
    // what each part holds, by its type (photos_parts.rs): no field for each
    parts: Arc<OfParts>,
    // much of the library is being read from the boxes (`first_read`)
    reading: Arc<std::sync::atomic::AtomicBool>,
    readings: Arc<std::sync::atomic::AtomicUsize>,
}
type Deleted = std::collections::BTreeMap<String, (commonty_photos_core::library::Album, commonty_photos_core::library::Details)>;
// fitted pictures this device keeps in memory
const MOST_FITTED: usize = 64 << 20;
#[derive(Default)]
struct Open(Option<Opened>);
impl OfSitting for Open {
    const APP: &'static str = "photos";
}
impl Drop for Open {
    // the threads fitting pictures are done with them first
    fn drop(&mut self) {
        if let Some(o) = &self.0 { o.fitted.close(); o.parts.locked(); }
    }
}
fn open(s: &Sitting) -> Option<Opened> { s.memory(|o: &mut Open| o.0.clone()).flatten() }

// What opening Photos needs, made ready at an unlock so it never waits for
// the client: this device's Photos cache key (unsealed off the unlock: a
// TPM's unsealing is slow) and the account's fingerprint key, for that
// sitting alone. Wiped at every lock; never the device key
#[derive(Default)]
struct Keys(Option<(Secret, Secret)>);
type Secret = zeroize::Zeroizing<[u8; 32]>;
impl OfSitting for Keys {
    const APP: &'static str = "photos";
}
// one opening (or key made) at a time, so one key is made and one library opened
static OPENING: Mutex<()> = Mutex::new(());

// this device's Photos cache key, sealed to its device key: made the first time
pub(crate) fn cache_key(dir: &std::path::Path, device_key: &dyn commonty_storage::keys::DeviceKey) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    commonty_storage::keys::key_in(dir, device_key).map_err(|e| e.to_string())
}

/// At an unlock: Photos' keys made ready behind it, for a person who has
/// used Photos here.
pub fn keep_keys(sitting: &Sitting, c: &commonty_storage::client::Client) {
    let photos = sitting.device().dir.join("photos");
    if !photos.join("key.sealed").exists() { return; }
    let Ok(gen0) = c.ring().gen(0) else { return };
    let fp = zeroize::Zeroizing::new(commonty_photos_core::fingerprint::key(&gen0.data));
    let device_key = c.device_key();
    sitting.device().behind("photos", move |s| {
        let key = {
            let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
            cache_key(&photos, device_key.as_ref())
        };
        drop(device_key);
        if let Ok(key) = key { s.memory(|k: &mut Keys| k.0 = Some((key, fp))); }
    });
}

// for the end-to-end tests (e2e.rs)
#[cfg(all(test, unix))]
pub fn keys_kept(device: &Device) -> bool {
    device.this_sitting().and_then(|s| s.memory(|k: &mut Keys| k.0.is_some())).unwrap_or(false)
}

/// The library closed as at a restart, its keys kept as an unlock keeps them.
#[cfg(all(test, unix))]
pub fn close_library(device: &Device) {
    let was = device.this_sitting().and_then(|s| s.memory(std::mem::take::<Open>));
    drop(was);
}

// The recent cache's cap: the person's "Keep recently viewed", less what
// the map's tiles and Movies' pictures take of it (one budget for all)
fn recent_cap(device: &Device) -> u64 {
    device.settings().cache_mb.saturating_mul(1 << 20).saturating_sub(commonty_app_device::hooks::held_except(device, &["photos"]))
}

/// What the recent cache holds now (the map's share of the budget).
pub fn recent_held(device: &Device) -> u64 {
    device.this_sitting().and_then(|s| open(&s)).map_or(0, |o| o.lib.read().recent_bytes())
}

/// "Keep recently viewed" changed: the open library's cache follows.
pub fn recap(device: &Device) {
    if let Some(o) = device.this_sitting().and_then(|s| open(&s)) { o.lib.read().set_recent(recent_cap(device)); }
}

pub struct Store<'a>(pub &'a Device);

// Entries, albums and their details: records every device changes, saved
// through core's saves, with how two sides of one are joined
fn record(name: &str) -> Option<merged::Join> {
    if name.contains(" (conflict from ") { return None; }
    if name.starts_with("photos/e/") { return Some(joined::entry); }
    if name.starts_with(store::DETAILS) { return Some(joined::details); }
    if name.starts_with(store::collages::DOCS) { return Some(commonty_photos_collage::join); }
    name.starts_with(store::ALBUMS).then_some(joined::album as merged::Join)
}

// an album or its details, which go through the saves whole too
fn of_album(name: &str) -> Option<merged::Join> {
    record(name).filter(|_| !name.starts_with("photos/e/"))
}

impl Store<'_> {
    fn saves(&self) -> commonty_app_device::saves::Saves { self.0.saves("photos") }
}

impl Blobs for Store<'_> {
    // read with no client held while the boxes answer (plans.rs); a record
    // changed here and not in storage yet, as changed
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        match record(name) {
            // no mark, as nearly always: known at once, no file gone through
            _ if name.starts_with("photos/gone/") && self.0.with_client(|c| Ok(c.heads_of(name).is_empty()))? => Err(format!("{name} is not there")),
            Some(join) if self.saves().waits() => self.saves().update_joined(name, join, &mut |_| Ok(None))?.ok_or_else(|| format!("{name} is not there")),
            _ => self.saves().range(name, 0, u64::MAX),
        }
    }
    // a small file by Device::save_file (plain screen state into the inbox
    // while a sync runs, anything else into the client), larger ones as the
    // uploader does
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        commonty_app_core::apps::declared("photos", name)?;
        commonty_app_device::plans::changed(&self.0.dir, name);
        if let Some(join) = of_album(name) {
            return self.saves().update_joined(name, join, &mut |_| Ok(Some(bytes.to_vec()))).map(|_| ());
        }
        if bytes.len() <= commonty_app_device::reads::SAVE_FILE_MAX {
            return self.saves().write(name, bytes);
        }
        self.0.by("photos").with_client_mut_bg(|c| c.put(name, bytes).map(|_| ()).map_err(|e| self.0.write_failed(e)))
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        commonty_app_device::plans::changed(&self.0.dir, name);
        if of_album(name).is_some() {
            let s = self.saves();
            while let Some(stamp) = s.stamp(name)? { s.remove(name, stamp).map_err(|e| e.to_string())?; }
            return Ok(());
        }
        self.saves().delete(name)
    }
    // on this device's disk when it returns, a sync under way or not
    fn update(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        commonty_app_core::apps::declared("photos", name)?;
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.saves().update_joined(name, join, change)
    }
    fn update_here(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> {
        commonty_app_core::apps::declared("photos", name)?;
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.saves().update_here(name, join, change)
    }
    fn change(&self, name: &str, join: merged::Join, seen: Option<&str>, before: &[u8], mine: &[u8]) -> Result<(Option<String>, Vec<u8>), String> {
        commonty_app_core::apps::declared("photos", name)?;
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.saves().change_on(name, join, seen, before, mine)
    }
    fn put_stamped(&self, name: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        if of_album(name).is_some() { return self.put(name, bytes).map(|_| None); }
        commonty_app_core::apps::declared("photos", name)?;
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.saves().put_stamped(name, bytes)
    }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        let stamp = |v: &commonty_storage::VersionId| format!("{}.{}", v.device, v.seq);
        let named = |c: &commonty_storage::client::Client| match &c.heads_of(prefix)[..] {
            // one file, by its whole name: looked up, the others not gone through
            [one] => vec![(prefix.to_string(), stamp(&one.id))],
            _ => c.list_under(prefix).into_iter().map(|l| (l.name, stamp(&l.version))).collect(),
        };
        // albums are listed from the read copy, which no sync holds
        let mut all: Vec<(String, String)> = match of_album(prefix) {
            Some(_) => named(&*self.0.read_copy()?),
            None => self.0.with_client(|c| Ok(named(c)))?,
        };
        // what storage has not heard of yet: made, changed or let go here
        self.saves().overlay(prefix, &mut all)?;
        // its own names only: any other file there is the person's, never read,
        // joined or freed as the app's
        all.retain(|(n, _)| commonty_app_core::apps::own_file(n));
        Ok(all)
    }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        commonty_app_core::apps::declared("photos", name)?;
        commonty_app_device::plans::changed(&self.0.dir, name);
        self.0.by("photos").take_file(name, r)
    }

    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> { self.saves().range(name, offset, len) }
    fn age(&self) -> Option<i64> {
        self.0.change_age().map(|a| a as i64)
    }
}

// one bundle up through the upload steps, the client held only between them
pub(crate) fn send(d: &Device, up: commonty_storage::client::Upload) -> Result<(), String> {
    let p = up.prepare().map_err(|e| d.write_failed(e))?;
    if !d.by("photos").with_client_mut_bg(|c| c.start_upload(&p).map_err(|e| d.write_failed(e)))? { return Err("the upload was taken meanwhile".into()); }
    p.send().map_err(|e| e.to_string())?;
    for w in d.by("photos").with_client_mut_bg(|c| c.finish_upload(p).map_err(|e| d.write_failed(e)))? { eprintln!("upload: {w}"); }
    Ok(())
}

/// An import's writes: its files (originals, screen pictures) sealed from
/// their source straight to the boxes together, a bundle at a time, never
/// into this device's cache (storage's direct.rs); the rest as `Store`.
/// With no boxes in the account yet, or `here`, files are saved as any other
/// is: sealed on this device, and sent by the next sync.
pub struct Sending<'a> {
    d: &'a Device,
    pub(crate) here: bool,
    session: Mutex<Option<commonty_storage::client::Direct>>,
    // sessions given up: what was sent in one is not stored, so nothing
    // stored before it is committed (`sources_done`)
    aborts: commonty_photos_store::library::Aborts,
    // a send to the boxes failed: the import goes on later by itself
    pub boxes_failed: std::sync::atomic::AtomicBool,
}

impl<'a> Sending<'a> {
    pub fn new(d: &'a Device) -> Sending<'a> { Sending { d, here: false, session: Mutex::new(None), aborts: Default::default(), boxes_failed: Default::default() } }

    /// Nothing is sent from here: the next sync does
    pub(crate) fn kept_here(&mut self) { self.here = true; }

    fn send(&self, up: commonty_storage::client::Upload) -> Result<(), String> { send(self.d, up) }
    pub(crate) fn failed_boxes(&self) -> bool { self.boxes_failed.load(std::sync::atomic::Ordering::SeqCst) }

    fn abort(&self) {
        if let Some(d) = self.session.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.aborts.aborted();
            let _ = self.d.by("photos").with_client_mut_bg(|c| { c.direct_abort(d); Ok(()) });
        }
    }

    fn failed(&self, e: String) -> String {
        self.boxes_failed.store(true, std::sync::atomic::Ordering::SeqCst);
        self.abort();
        e
    }
}

impl Drop for Sending<'_> {
    fn drop(&mut self) { self.abort(); }
}

impl Blobs for Sending<'_> {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { Store(self.d).get(name) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { Store(self.d).put(name, bytes) }
    fn delete(&self, name: &str) -> Result<(), String> { Store(self.d).delete(name) }
    fn update(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> { Store(self.d).update(name, join, change) }
    fn update_here(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> { Store(self.d).update_here(name, join, change) }
    fn change(&self, name: &str, join: merged::Join, seen: Option<&str>, before: &[u8], mine: &[u8]) -> Result<(Option<String>, Vec<u8>), String> { Store(self.d).change(name, join, seen, before, mine) }
    fn put_stamped(&self, name: &str, bytes: &[u8]) -> Result<Option<String>, String> { Store(self.d).put_stamped(name, bytes) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> { Store(self.d).list(prefix) }
    fn age(&self) -> Option<i64> { Store(self.d).age() }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> { Store(self.d).get_range(name, offset, len) }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> { Store(self.d).put_reader(name, r) }

    fn put_source(&self, name: &str, r: &mut dyn std::io::Read, len: u64) -> Result<(), String> {
        commonty_app_core::apps::declared("photos", name)?;
        if self.here || !self.d.with_client(|c| Ok(c.direct_possible()))? { return Store(self.d).put_reader(name, r); }
        commonty_app_device::plans::changed(&self.d.dir, name);
        let mut g = self.session.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_none() { *g = Some(self.d.with_client(|c| c.direct_begin().map_err(|e| self.d.write_failed(e))).map_err(|e| self.failed(e))?); }
        let Some(d) = g.as_mut() else { return Err("no save under way".into()) };
        self.d.with_client(|c| c.direct_file(d, name, len).map_err(|e| self.d.write_failed(e)))?;
        let mut buf = vec![0u8; 4 << 20];
        let out = (|| loop {
            // a killed program, or a lock, stops it here
            self.d.photos_unlocked()?;
            let mut n = 0;
            while n < buf.len() {
                let k = r.read(&mut buf[n..]).map_err(|e| format!("{name}: {e}"))?;
                if k == 0 { break; }
                n += k;
            }
            if n == 0 { return Ok(()); }
            let mut at=0;
            while at<n {
                let (used,up) = self.d.by("photos").with_client_mut_bg(|c| c.direct_add_part(d, &buf[at..n]).map_err(|e| self.d.write_failed(e)))?;
                at+=used;
                if let Some(up) = up { self.send(up).inspect_err(|_| self.boxes_failed.store(true, std::sync::atomic::Ordering::SeqCst))?; }
            }
        })();
        drop(g);
        if out.is_err() { self.abort(); }
        out
    }

    fn sources_done(&self) -> Result<(), String> {
        let session = self.session.lock().unwrap_or_else(|e| e.into_inner()).take();
        // a session given up since the last: what was stored before it is
        // not on the boxes, and a later session is given up with it
        if !self.aborts.clean() {
            if let Some(d) = session { let _ = self.d.by("photos").with_client_mut_bg(|c| { c.direct_abort(d); Ok(()) }); }
            self.boxes_failed.store(true, std::sync::atomic::Ordering::SeqCst);
            return Err("a send to the boxes stopped part way".into());
        }
        let Some(mut d) = session else { return Ok(()) };
        let last = self.d.by("photos").with_client_mut_bg(|c| Ok(c.direct_last(&mut d)))?;
        if let Some(up) = last {
            if let Err(e) = self.send(up) {
                self.boxes_failed.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = self.d.by("photos").with_client_mut_bg(|c| { c.direct_abort(d); Ok(()) });
                return Err(e);
            }
        }
        self.d.by("photos").with_client_mut_bg(|c| c.direct_commit(d).map(|_| ()).map_err(|e| self.d.write_failed(e)))
    }
}

// One import's writes at a time (an import, a program's, a backup's): what
// they place and store is never raced by another's. The library itself is
// held only to read where a file goes and to commit
pub(crate) static WRITERS: Mutex<()> = Mutex::new(());
/// One writer of the library at a time (imports, the mending pass).
pub fn writer() -> std::sync::MutexGuard<'static, ()> { WRITERS.lock().unwrap_or_else(|e| e.into_inner()) }

/// What `photos_bring` did: each file's result with its original's hash and
/// whether this device lacked the room for it, and whether a send to the
/// boxes failed.
pub type Brought = (Vec<(Added, Option<[u8; 32]>, bool)>, bool);

/// A file to bring into Photos: held whole, or too large to (read in parts).
pub enum Bring {
    Whole(Upload),
    Big(Picked, Upload),
    /// the same, from a source that is no file here
    Parts(Parts, Upload),
}
/// Opened from its start each time, any part of it to be gone to
pub type Parts = Box<dyn Fn() -> std::io::Result<Box<dyn store::ReadSeek>> + Send + Sync>;

/// A picked file, held whole or, too large for that, to be read in parts.
pub fn to_bring(file: Picked, from: &str) -> std::io::Result<Bring> {
    use std::io::Read;
    let big = commonty_photos_store::library::BIG;
    let mut up = Upload { name: file.name.clone(), bytes: vec![], from: Some(from.into()), modified: file.modified, given: Default::default() };
    if file.size.is_none_or(|s| s < big) {
        file.open()?.take(big).read_to_end(&mut up.bytes)?;
        if (up.bytes.len() as u64) < big { return Ok(Bring::Whole(up)); }
        up.bytes = vec![];
    }
    Ok(Bring::Big(file, up))
}

/// The library reads what changed under photos/ (only those entries and
/// packs: library.rs, refresh): the screen reads the library's own list
pub fn read_again(device: &Device) {
    let done = opened(device).and_then(|o| {
        crate::photos_after::refresh(device, &o.lib)?;
        crate::photos_after::around(device, &o.lib, || crate::photos_compare::bring_back(device, &o.lib))?;
        o.lib.read().keep_index(&Store(device))
    });
    if let Err(e) = done {
        eprintln!("photos not read again: {e}");
    }
    crate::photos_words::again(device);
    // what is kept on this device is told by the library, read by now
    device.here_soon();
}

// The library read from the read copy, so a sync that has the client is not
// waited for; writes go as `Store`'s
struct FirstRead<'a> { store: Store<'a>, sitting: Sitting }

impl FirstRead<'_> {
    // none once the app is locked, nor for the unlock after it
    fn view(&self) -> Result<Arc<commonty_storage::client::Client>, String> {
        if self.sitting.now() { self.store.0.read_copy() } else { Err("locked".into()) }
    }
}

impl Blobs for FirstRead<'_> {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.view()?.get(name).map_err(|e| e.to_string()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.store.put(name, bytes) }
    fn delete(&self, name: &str) -> Result<(), String> { self.store.delete(name) }
    fn update(&self, name: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> { self.store.update(name, join, change) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.view()?.list().into_iter().filter(|l| l.name.starts_with(prefix)).map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect())
    }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> { self.store.put_reader(name, r) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> { self.view()?; self.store.get_range(name, offset, len) }
    fn age(&self) -> Option<i64> { self.store.age() }
}

/// A library this device has little of (a phone just added) is read behind
/// Photos when it is opened, and shown as it comes: whether that is going on.
/// An error while the account's files are not listed here yet, or when
/// nothing of it came: the page asks again.
fn first_read(device: &Device, o: &Opened) -> Result<bool, String> {
    const FEW: usize = 50;
    const FIRST: std::time::Duration = std::time::Duration::from_secs(10);
    const AGAIN: std::time::Duration = std::time::Duration::from_secs(15);
    let sitting = device.this_sitting().ok_or("locked")?;
    let b = FirstRead { store: Store(device), sitting: sitting.clone() };
    // once begun, to the last of it; one that never comes is not asked for ever
    let far = |l: &Photos| {
        let (lacks, began) = (l.lacks(&b)?, o.readings.load(SeqCst));
        Ok::<_, String>(!l.was_read() || lacks >= FEW || (lacks > 0 && (1..20).contains(&began)))
    };
    if !far(&o.lib.read())? { return Ok(false); }
    if b.list("photos/e/")?.is_empty() {
        return if device.inner().synced == 0 { Err("the account's files are not listed here yet".into()) } else { Ok(false) };
    }
    let (say, ended) = std::sync::mpsc::channel();
    if !o.reading.swap(true, SeqCst) {
        o.readings.fetch_add(1, SeqCst);
        let own = o.clone();
        let begun = device.behind("photos", move |sitting| {
            let began = std::time::Instant::now();
            // (what another device hid or threw away meanwhile, the parts hear of)
            let b = FirstRead { store: Store(sitting.device()), sitting: sitting.clone() };
            let read = crate::photos_after::around(sitting.device(), &own.lib, || own.lib.refresh(&b));
            eprintln!("photos: read for the first time here in {} ms, {} not read{}", began.elapsed().as_millis(), own.lib.read().unread(), read.as_ref().err().map_or(String::new(), |e| format!(": {e}")));
            let stopped = (read.is_err() || own.lib.read().unread() > 0) && sitting.now();
            let _ = say.send(read);
            // nothing of the library is held while it waits: a lock lets go of it
            let reading = own.reading.clone();
            drop(own);
            // out of reach, or the minute's requests used up: asked again then
            if stopped { std::thread::sleep(AGAIN); }
            reading.store(false, SeqCst);
        });
        // locked meanwhile
        if !begun { o.reading.store(false, SeqCst); }
    } else { drop(say); }
    // the first of it, or why not. What was added here is shown at once
    let some = || { let l = o.lib.read(); l.was_read() || !l.is_empty() };
    let from = std::time::Instant::now();
    while !some() && from.elapsed() < FIRST && sitting.now() {
        match ended.recv_timeout(std::time::Duration::from_millis(20)) {
            Ok(read) => { read?; break; }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                if !o.reading.load(SeqCst) { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(_) => {}
        }
    }
    if some() { far(&o.lib.read()) } else { Err("not read yet".into()) }
}

fn photos(device: &Device) -> Result<Arc<Shared>, String> { opened(device).map(|o| o.lib) }
/// What each part of Photos holds while the library is open.
pub(crate) fn parts(device: &Device) -> Result<Arc<OfParts>, String> { opened(device).map(|o| o.parts) }

/// This opening's token: what the window's picture addresses carry.
pub fn session_token(device: &Device) -> Result<String, String> { opened(device).map(|o| o.token) }
/// The one photo zoomed into now, the library's or a shared album's
pub(crate) fn zoomed(device: &Device) -> Result<Arc<Zoomed<commonty_photos_render::Deep>>, String> { opened(device).map(|o| o.deep) }
pub fn library_of(device: &Device) -> Result<Arc<Shared>, String> { photos(device) }
pub(crate) fn with_looks<T>(device: &Device, f: impl FnOnce(&Shared, &crate::photos_similar::Looks) -> Result<T, String>) -> Result<T, String> { opened(device).and_then(|o| f(&o.lib, &o.parts.of::<crate::photos_similar::Looks>())) }
/// Whether the person has used Photos on this device (its key is here).
pub fn used_here(device: &Device) -> bool { device.dir.join("photos").join("key.sealed").exists() }

// an edit as the window sends it; none: no edits
pub(crate) fn recipe(v: &Value) -> Result<Option<commonty_photos_core::recipe::Recipe>, String> {
    if v.is_null() { return Ok(None); }
    serde_json::from_value(v.clone()).map(Some).map_err(|e| e.to_string())
}

fn opened(device: &Device) -> Result<Opened, String> {
    let s = device.this_sitting().ok_or("locked")?;
    if let Some(o) = open(&s) { return Ok(o); }
    let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(o) = open(&s) { return Ok(o); }
    let dir = device.dir.join("photos");
    // the keys kept from this sitting's unlock: a sync holding the client
    // never holds Photos up. Else the client's, for the device key (the file
    // and the unsealing, a TPM's on some devices, wait outside the device's
    // state, which the status reads: 2026-12-10, 237 ms behind an unlock)
    let ready = s.memory(|k: &mut Keys| k.0.clone()).ok_or("locked")?;
    let (key, fp_key) = match ready {
        Some(k) => k,
        None => {
            // the read copy, so a sync that has the client is not waited for
            let c = device.read_copy()?;
            let gen0 = c.ring().gen(0).map_err(|e| e.to_string())?;
            let (device_key, fp) = (c.device_key(), zeroize::Zeroizing::new(commonty_photos_core::fingerprint::key(&gen0.data)));
            (cache_key(&dir, device_key.as_ref())?, fp)
        }
    };
    let (key, fp_key) = (*key, *fp_key);
    let p = Arc::new(Shared::new(Photos::open_with(&dir.join("cache"), key, fp_key, recent_cap(device))?));
    // a picture here goes only once its other copy is Stored on the boxes
    p.read().set_safe(commonty_app_device::plans::safe(device.dir.clone()));
    let token = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    let weak = Arc::downgrade(&p);
    let fitted = Fitted::new(MOST_FITTED, Box::new(move |id, size| {
        let lib = weak.upgrade()?;
        let i = commonty_photos_core::fingerprint::parse(id)?;
        let read = lib.read();
        // one with edits is made when it is asked for: they are in storage
        if shown_as(read.get(&i, false)?).is_some() { return None; }
        read.screen_local(&i, size)
    }));
    let o = Opened { lib: p, token, fitted, deep: Arc::default(), compared: Arc::default(), parts: Arc::default(), looking: Arc::default(), deleted: Arc::default(), reading: Arc::default(), readings: Arc::default() };
    s.memory(|m: &mut Open| m.0 = Some(o.clone())).ok_or("locked")?;
    Ok(o)
}

// This version opened the library and answered: what an older version kept
// here may go now (never before, so going back to it finds what it left),
// within the cap and only what is on the boxes (cache.rs, Recent)
fn settle(device: &Device, lib: &Photos) {
    if lib.settled() { return; }
    lib.settle();
    // shared albums' pictures were kept whole here before they moved into
    // the recent cache: copies of files on the boxes, let go
    if let Ok(d) = std::fs::read_dir(device.dir.join("photos").join("cache")) {
        for e in d.filter_map(|e| e.ok()) {
            let n = e.file_name().to_string_lossy().into_owned();
            if ["local_shared_t_", "local_shared_s_", "local_shared_m_"].iter().any(|p| n.starts_with(p)) { let _ = std::fs::remove_file(e.path()); }
        }
    }
}

// the months as the page has them: each with its days and their counts
fn summed(months: &[days::Days]) -> Value { json!(months.iter().map(|m| json!({ "month": m.month, "count": m.count, "days": m.days })).collect::<Vec<_>>()) }

/// What dates in words are measured from: `today` as the page has it (days
/// since 1970), else this device's in UTC; and south of the equator when most
/// of the timeline's photos with a place are from there.
pub(crate) fn search_now(lib: &Photos, today: Option<i64>) -> crate::when::Now {
    let (south, all) = lib.timeline().iter().filter_map(|i| i.place.as_ref()).fold((0, 0), |(s, n), p| (s + usize::from(p.lat < 0.0), n + 1));
    crate::when::Now { day: today.unwrap_or_else(|| (commonty_app_device::device::now() / 86_400) as i64), south: south * 2 > all }
}

type Suggested = Vec<(&'static str, String, String, usize)>;
/// A search's photos in the grid's order, each with its month, and what may
/// be meant by what is typed. Looked for again as it is opened (`anew`), and
/// kept from then on for its months
fn found(device: &Device, p: &Shared, typed: &str, today: Option<i64>, anew: bool) -> Result<(photos_search::Found, Suggested), String> {
    let s = device.this_sitting().ok_or("locked")?;
    if !anew {
        if let Some(ids) = s.memory(|m: &mut photos_search::Last| m.0.as_ref().filter(|l| l.0 == typed).map(|l| l.1.clone())).ok_or("locked")? { return Ok((ids, Vec::new())); }
    }
    let words = crate::photos_words::open(device);
    let names = crate::photos_people::names(device);
    let lib = p.read();
    let words = words.read();
    let (albums, now) = (lib.albums_shown(false), search_now(&lib, today));
    let query = photos_search::Query::of(typed, now);
    let (of, towns) = (photos_search::albums_of(&albums), crate::towns::towns(device));
    let who = |i: &commonty_photos_core::library::Item| names.get(&hex::encode(i.id)).map_or(&[][..], Vec::as_slice);
    let all: Vec<_> = lib.timeline().into_iter().filter(|i| !i.hidden).map(|i| (i, i.place.as_ref().and_then(|p| crate::map::near(p.lat, p.lon)), of.get(&i.id).map_or(&[][..], Vec::as_slice), who(i))).collect();
    let read = |i| { let words = &words; move |w: &str| crate::photos_words::says(words, i, w) };
    let mut entries: Vec<_> = all.iter().filter(|(i, town, albums, who)| query.finds_or(i, *town, albums, who, read(i)) || i.place.as_ref().and_then(|p| towns.nearest(p.lat, p.lon)).is_some_and(|t| query.finds_or(i, Some(&t.name), albums, who, read(i)))).map(|(i, ..)| commonty_photos_core::library::entry(i)).collect();
    entries.sort_by(days::order);
    let mut ids: Vec<_> = entries.iter().map(|e| (days::stands(e), e.id)).collect();
    // what only looks like the words, under the rest: a month of no number
    let shown = |i: &[u8; 32]| lib.get(i, false).filter(|i| !i.hidden && i.trashed.is_none());
    let like = crate::photos_find::like(&s, (typed, now), shown, &ids);
    ids.extend(like.into_iter().map(|i| ((0, 0), i)));
    let ids = Arc::new(ids);
    let suggested = if anew { photos_search::suggest(typed, now, &all) } else { Vec::new() };
    s.memory(|m: &mut photos_search::Last| m.0 = Some((typed.to_string(), ids.clone()))).ok_or("locked")?;
    Ok((ids, suggested))
}

fn view(v: &Value) -> Result<View, String> {
    Ok(match v["view"].as_str().unwrap_or("timeline") {
        "timeline" => View::Timeline, "archive" => View::Archive, "favourites" => View::Favourites, "hidden" => View::Hidden, "hiddenTrash" => View::HiddenTrash,
        "trash" => View::Trash,
        _ => return Err("no such view".into()),
    })
}
pub(crate) fn id(v: &Value) -> Result<[u8; 32], String> {
    commonty_photos_core::fingerprint::parse(v["id"].as_str().ok_or("say which photo")?).ok_or_else(|| "not a photo's id".into())
}
// `tile`: whether the grid has a picture for it (none for a video, HEIC or
// a file too large to read whole): the grid draws those as what they are,
// never as an empty place
// `edit`: a photo that shows with edits; another number is another picture,
// and its size is what the edits leave
fn entry(lib: &Photos, e: &index::Entry) -> Value {
    let of = lib.library().get(&e.id).filter(|i| i.media != 1);
    let edit = of.and_then(shown_as);
    let (_, _, w, h) = of.and_then(|i| i.edits.as_ref()).map_or((0, 0, e.width, e.height), |r| r.frame(e.width, e.height));
    let mut v = json!({ "id": hex::encode(e.id), "taken": e.taken, "offset": e.offset_minutes, "w": w, "h": h, "edit": edit,
        "sure": e.sure as u8, "media": e.media as u8, "flags": e.flags, "duration": e.duration_ms, "tile": lib.has_tile(&e.id), "left": lib.library().get(&e.id).and_then(|i| i.trashed).map(|t| days::left(t, lib.trash_days(), commonty_app_device::device::now() as i64)),
        "collage": of.and_then(store::collages::of) });
    // said with the photo to who does not see it; most have none
    if let Some(c) = lib.library().get(&e.id).and_then(|i| i.caption.as_ref()).filter(|c| !c.is_empty()) { v["caption"] = json!(c); }
    v
}
// `under`: so many more that others show for (photos_series.rs)
fn months_of(lib: &Photos, v: View, months: &[days::Days]) -> Value {
    let under = if v == View::Timeline { lib.under() } else { Default::default() };
    json!(months.iter().map(|m| json!({ "month": m.month, "count": m.count, "days": m.days, "under": under.get(&m.month).unwrap_or(&0) })).collect::<Vec<_>>())
}
// in the timeline, one that shows for others says for which (photos_series.rs)
fn in_view(lib: &Photos, v: View, e: &index::Entry) -> Value {
    let mut one = entry(lib, e);
    if let Some(of) = (v == View::Timeline).then(|| lib.shows_for(&e.id)).flatten() { one["of"] = json!(of.iter().map(hex::encode).collect::<Vec<_>>()); }
    one
}
// `film`: one that plays (photos_mend.rs joins it, moment.js plays it)
fn entries<'a>(lib: &Photos, v: Option<View>, of: impl Iterator<Item = &'a index::Entry>) -> Vec<Value> {
    let moving = lib.library().moving();
    of.map(|e| { let mut one = v.map_or_else(|| entry(lib, e), |v| in_view(lib, v, e)); if moving.contains(&e.id) { one["film"] = photos_live::film_of(lib.library().get(&e.id)); } one }).collect()
}
// none for one shown as it was taken. An edit with nothing in it is one a
// version left something out of that it does not know (a filter), for none is
// saved so: the record beside the entry has it whole
pub(crate) fn shown_as(i: &commonty_photos_core::library::Item) -> Option<i64> { i.edits.as_ref().filter(|_| i.media != 1).map(|_| i.changed) }

// What is saved of it, whole. The record that has it whole not read now: as
// the entry has it, with a solid cover where something is blurred
pub(crate) fn saved_edit(device: &Device, i: &commonty_photos_core::library::Item) -> Option<commonty_photos_core::recipe::Recipe> {
    shown_as(i)?;
    commonty_photos_store::marks::read(&Store(device), i).ok().and_then(|e| e.edits).or_else(|| i.edits.clone())
}
// A picture of the photo with its edits drawn, as the editor shows it. One
// they cannot be drawn on is shown as it was taken, never where that would
// uncover what is blurred
pub(crate) fn with_edits(device: &Device, i: &commonty_photos_core::library::Item, picture: Vec<u8>) -> Result<Vec<u8>, String> {
    let Some(r) = saved_edit(device, i) else { return Ok(picture) };
    edited_here(device, &picture, &r, Some((i.width, i.height))).or_else(|e| if r.blurs() { Err(e) } else { eprintln!("photos: edits not drawn: {e}"); Ok(picture) })
}
// a photo's own pixels are held by its id; with its edits, by this
pub(crate) fn with_edits_id(id: &[u8; 32], edit: i64) -> [u8; 32] { *blake3::hash(&[&id[..], &edit.to_le_bytes()].concat()).as_bytes() }

/// An edit drawn with this account's own stickers and fonts (photos-render, `edited_with`)
pub(crate) fn edited_here(device: &Device, picture: &[u8], r: &commonty_photos_core::recipe::Recipe, whole: Option<(u32, u32)>) -> Result<Vec<u8>, String> {
    commonty_photos_render::edited_with(picture, r, whole, &commonty_photos_store::stickers::On { b: &Store(device), shelf: device })
}

/// The edits saved of it, whole: an entry may hold less of them (marks.rs).
/// None for one without, for one that changes its film alone, and for a video; an error where they cannot be read
pub(crate) fn whole_edit(device: &Device, i: &commonty_photos_core::library::Item) -> Result<Option<commonty_photos_core::recipe::Recipe>, String> {
    if shown_as(i).is_none() { return Ok(None); }
    Ok(commonty_photos_store::marks::read(&Store(device), i)?.edits.filter(|r| !r.is_empty() && !commonty_photos_core::motion::shows(Some(r))))
}
/// What the edited photo is saved as: a JPEG beside its original
pub(crate) fn edited_name(name: &str) -> String { format!("{}-edited.jpg", name.rsplit_once('.').map_or(name, |(n, _)| n)) }

/// What a file of a photo says of it, where its owner saves it for themselves
pub(crate) fn known(i: &commonty_photos_core::library::Item) -> commonty_photos_core::exif::Known<'_> {
    commonty_photos_core::exif::Known { taken: i.taken, offset_minutes: i.offset_minutes, place: i.place.as_ref().map(|p| (p.lat, p.lon)), camera: i.camera.as_deref(), caption: i.caption.as_deref() }
}

/// It, for the person's own disk and programs they let in: with the photo's
/// date, place, camera and caption, as the original has them. What others get
/// says the date alone (commonty_photos_store::copies::drawn)
pub(crate) fn edited_file(device: &Device, i: &commonty_photos_core::library::Item, original: &[u8], r: &commonty_photos_core::recipe::Recipe) -> Result<Vec<u8>, String> {
    Ok(commonty_photos_core::exif::with_details(&edited_here(device, original, r, None)?, &known(i)))
}
/// Android's own part of the app takes a file to be saved in one piece, in
/// the little memory it has
pub const MOST_ON_A_PHONE: u64 = 100 << 20;
pub const TOO_LARGE_ON_A_PHONE: &str = "This one is too large to save on a phone. Save it on a computer.";
// what a download saves of it, and its name: its original with `edits` drawn
fn as_shown(device: &Device, i: &commonty_photos_core::library::Item, edits: Option<commonty_photos_core::recipe::Recipe>, original: Vec<u8>) -> Result<(String, Vec<u8>), String> {
    match edits {
        Some(r) => Ok((edited_name(&i.name), edited_file(device, i, &original, &r)?)),
        None => Ok((i.name.clone(), original)),
    }
}

/// What photos.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait PhotosExt {
    fn photos_unlocked(&self) -> Result<(), String>;
    fn hidden_open(&self) -> bool;
    fn photos_open_hidden(&self, pin: &Option<zeroize::Zeroizing<String>>) -> Result<Value, String>;
    fn photos_close_hidden(&self) -> Result<Value, String>;
    fn photos_weekly(&self);
    fn photos_bring(&self, files: Vec<Bring>) -> Result<Brought, String>;
    fn photos_bring_with(&self, files: Vec<Bring>, once: bool) -> Result<Brought, String>;
    fn photos_bring_to(&self, files: Vec<Bring>, once: bool, here: bool) -> Result<Brought, String>;
    fn photos_album_named_add(&self, name: &str, ids: &[[u8; 32]]) -> Result<(), String>;
    fn photos_original(&self, action: &Value) -> Result<(String, Vec<u8>), String>;
    fn photos_download(&self, action: &Value) -> Result<(String, Vec<u8>), String>;
    fn photos_download_name(&self, action: &Value) -> Result<String, String>;
    fn photos_add_picked(&self, files: Vec<Picked>) -> Result<Value, String>;
    fn photos_original_from(&self, action: &Value, fetch: Fetch) -> Result<(String, Vec<u8>), String>;
    #[cfg(not(target_os = "android"))]
    fn photos_download_start(&self, action: &Value, folder: PathBuf) -> Result<usize, String>;
    #[cfg(not(target_os = "android"))]
    fn photos_download_from(&self, action: &Value, folder: PathBuf, fetch: Fetch) -> Result<usize, String>;
    #[cfg(not(target_os = "android"))]
    fn photos_download_state(&self) -> Result<Value, String>;
    #[cfg(not(target_os = "android"))]
    fn photos_download_stop(&self) -> Result<Value, String>;
    fn photos_add(&self, files: Vec<(String, Vec<u8>, i64)>) -> Result<Value, String>;
    fn photos_prefetch(&self, action: &Value);
    fn photos(&self, action: &Value) -> Result<Value, String>;
    fn photo_bytes(&self, path: &str) -> Result<(Vec<u8>, &'static str, bool), String>;
    fn photos_warm_videos(&self, action: &Value);
    fn video_bytes(&self, path: &str, start: u64, len: u64) -> Result<Played, String>;
}

// What became of a file the person added, for the page (added.js)
fn added_json(name: &str, a: &Added) -> Value {
    match a {
        Added::Entry { id, shared } => json!({ "id": hex::encode(id), "shared": shared }),
        Added::Failed(e) => not_added(name, e),
    }
}

// how long after a send that no box took the next files a person adds are
// saved here without one being tried
const NO_ANSWER: std::time::Duration = std::time::Duration::from_secs(60);
#[derive(Default)]
struct NoAnswer(Option<std::time::Instant>);
impl OfSitting for NoAnswer { const APP: &'static str = "photos"; }

// A file the person added is in whether a box answers or not: straight to the
// boxes, or where they did not take it, on this device until they do
pub(crate) fn added_whatever_answers(d: &Device, file: impl Fn() -> Result<Bring, String>) -> Result<Added, String> {
    let s = d.this_sitting().ok_or("locked")?;
    let lately = s.memory(|n: &mut NoAnswer| n.0).flatten().is_some_and(|t| t.elapsed() < NO_ANSWER);
    let one = |here: bool| -> Result<(Added, bool), String> {
        let (mut all, away) = d.photos_bring_to(vec![file()?], false, here)?;
        Ok((all.pop().ok_or("nothing added")?.0, away))
    };
    if !lately && !d.online.offline() {
        match one(false) {
            Ok((added, away)) if !away || matches!(added, Added::Entry { .. }) => return Ok(added),
            Ok(_) => { s.memory(|n: &mut NoAnswer| n.0 = Some(std::time::Instant::now())); }
            // it may be like one that only the boxes have
            Err(_) => d.photos_unlocked()?,
        }
    }
    one(true).map(|(a, _)| a)
}

fn not_added(name: &str, why: &str) -> Value {
    json!({ "name": name, "error": why.strip_prefix(name).and_then(|w| w.strip_prefix(": ")).unwrap_or(why) })
}

impl PhotosExt for Device {
    /// Every Photos call first: refused while the device is locked.
    /// Never waits on a client out on the network (a sync): Photos reads
    /// from this device's copies, and a change waits for the client itself
    fn photos_unlocked(&self) -> Result<(), String> { self.unlocked_here() }

    fn hidden_open(&self) -> bool {
        self.this_sitting().and_then(|s| s.memory(|h: &mut HiddenUntil| h.0)).is_some_and(|t| commonty_app_device::device::now() < t)
    }

    /// The device's own check (its PIN, the phone's fingerprint or face),
    /// then the hidden folder is open for HIDDEN_OPEN.
    fn photos_open_hidden(&self, pin: &Option<zeroize::Zeroizing<String>>) -> Result<Value, String> {
        self.photos_unlocked()?;
        let s = self.this_sitting().ok_or("locked")?;
        self.ask_again(pin)?;
        s.memory(|h: &mut HiddenUntil| h.0 = commonty_app_device::device::now() + HIDDEN_OPEN).ok_or("locked")?;
        Ok(json!({ "ok": true, "for": HIDDEN_OPEN }))
    }

    /// Hidden locked again (the person left it): its next opening asks again.
    fn photos_close_hidden(&self) -> Result<Value, String> {
        if let Some(s) = self.this_sitting() {
            s.memory(|h: &mut HiddenUntil| h.0 = 0);
            if let Some(o) = open(&s) { o.deep.clear(); o.compared.clear(); o.parts.hidden_closed(); }
            crate::photos_select::leave(self, None);
            crate::photos_portrait::leave(self, None);
        }
        Ok(json!({ "ok": true }))
    }

    /// The freeing pass, when a week has gone by since it last ran here
    /// (`Photos::weekly`, its safety rules there): after an unlock has taken
    /// storage's state, only for a person who has used Photos on this device.
    fn photos_weekly(&self) {
        if self.photos_unlocked().is_err() || !self.dir.join("photos").join("key.sealed").exists() { return; }
        // a phone may hold only part of the library: it frees nothing
        if cfg!(target_os = "android") { return; }
        // it frees originals: only on what the others wrote, taken in lately
        if self.view_age().is_none_or(|a| a as i64 > commonty_photos_store::library::LAG) { return; }
        let Ok(p) = photos(self) else { return };
        match crate::photos_after::around(self, &p, || p.weekly(&Store(self), commonty_app_device::device::now() as i64)) {
            Ok(Some(f)) => {
                eprintln!("photos: weekly pass, {} left Trash, {} originals freed", f.left_trash, f.originals);
            }
            Ok(None) => {}
            Err(e) => eprintln!("photos: weekly pass not run: {e}"),
        }
        crate::photos_saved::alone(self);
    }

    /// Files brought into Photos one at a time (photos.md, Import): each
    /// one's work done and its bytes sent with nothing of the library held
    /// (`make`, `store`), only read to place it; then committed together.
    /// Each result with the original's hash; and whether a send to the
    /// boxes failed (the files then wait to go on by themselves).
    fn photos_bring(&self, files: Vec<Bring>) -> Result<Brought, String> { self.photos_bring_with(files, false) }

    /// The same; `once`: a file whose bytes the library holds already, in
    /// Trash too, gets no second entry (a phone's gallery, sent anew after
    /// the app was installed again). One too large to hold is not compared.
    fn photos_bring_with(&self, files: Vec<Bring>, once: bool) -> Result<Brought, String> { self.photos_bring_to(files, once, false) }

    /// The same; `here`: saved on this device with no box asked, and sent by
    /// the next sync, as any other file is
    fn photos_bring_to(&self, files: Vec<Bring>, once: bool, here: bool) -> Result<Brought, String> {
        self.photos_unlocked()?;
        let p = photos(self)?;
        let fp_key = p.read().fp_key();
        let _one = WRITERS.lock().unwrap_or_else(|e| e.into_inner());
        let mut b = Sending::new(self);
        b.here = here;
        let now = commonty_app_device::device::now() as i64;
        let mut out: Vec<(Added, Option<[u8; 32]>, bool)> = Vec::new();
        let mut ready: Vec<(store::Ready, [u8; 32])> = Vec::new();
        let finish = |ready: &mut Vec<(store::Ready, [u8; 32])>, out: &mut Vec<(Added, Option<[u8; 32]>, bool)>| -> Result<(), String> {
            let (rs, hashes): (Vec<store::Ready>, Vec<[u8; 32]>) = std::mem::take(ready).into_iter().unzip();
            let before = self.refused_for_room();
            let added = p.finish(&b, rs, now)?;
            let full = self.refused_for_room() != before;
            out.extend(added.into_iter().zip(hashes).map(|(a, h)| { let room = full && matches!(a, Added::Failed(_)); (a, Some(h), room) }));
            Ok(())
        };
        for f in files {
            // a killed program, or a lock, stops between files
            if let Err(e) = self.photos_unlocked() { finish(&mut ready, &mut out)?; return Err(e); }
            let step = |mut made: store::Made, ready: &mut Vec<(store::Ready, [u8; 32])>, out: &mut Vec<(Added, Option<[u8; 32]>, bool)>| -> Result<(), String> {
                let hash = made.hash();
                if here { made.compared_with_none(); }
                // brought in before: that entry it is, in Trash too
                if let Some(id) = made.id().filter(|id| p.read().library().get(id).is_some()) { finish(ready, out)?; out.push((Added::Entry { id, shared: true }, Some(hash), false)); return Ok(()); }
                if ready.iter().any(|(r, _)| r.may_match(&made)) { finish(ready, out)?; }
                let (placed, there) = { let lib = p.read(); let placed = lib.place(&b, &mut made)?; let there = lib.already(&placed).filter(|_| once); (placed, there) };
                self.photos_unlocked()?;
                if let Some(id) = there { finish(ready, out)?; out.push((Added::Entry { id, shared: true }, Some(hash), false)); return Ok(()); }
                let before = self.refused_for_room();
                match store::store(&b, made, placed) {
                    Ok(r) => ready.push((r, hash)),
                    Err(e) => { let room = self.refused_for_room() != before; finish(ready, out)?; out.push((Added::Failed(e), Some(hash), room)); }
                }
                Ok(())
            };
            let f = match f {
                Bring::Big(file, up) => Bring::Parts(Box::new(move || Ok(Box::new(file.open_parts()?))), up),
                f => f,
            };
            match f {
                Bring::Whole(up) => step(store::import_pool().install(|| store::make(&fp_key, up)), &mut ready, &mut out)?,
                Bring::Big(..) => {}
                Bring::Parts(open, up) => {
                    let name = up.name.clone();
                    let opener: Opener = &open;
                    match store::make_big(&fp_key, opener, up) {
                        Ok(made) => step(made, &mut ready, &mut out)?,
                        Err(e) => { finish(&mut ready, &mut out)?; out.push((Added::Failed(format!("{name}: {e}")), None, false)); }
                    }
                }
            }
        }
        finish(&mut ready, &mut out)?;
        Ok((out, b.boxes_failed.load(std::sync::atomic::Ordering::SeqCst)))
    }

    /// Entries put in the album of this name, made if there is none.
    fn photos_album_named_add(&self, name: &str, ids: &[[u8; 32]]) -> Result<(), String> {
        self.photos_unlocked()?;
        let p = photos(self)?;
        let mut lib = p.write();
        let b = Store(self);
        let album = lib.album_named(&b, name, commonty_app_device::device::now() as i64)?;
        lib.album(&b, &album, |l| l.album_add(&album, ids))
    }

    /// What Download saves, and its name: the photo with its edits, or the
    /// original only where `what` says so. Edits that cannot be read or drawn
    /// now are an error, never the original instead: something may be blurred.
    fn photos_download(&self, action: &Value) -> Result<(String, Vec<u8>), String> {
        if action["collage"].is_string() { return crate::photos_collage::file(self, action); }
        if action["what"] == "original" { return self.photos_original(action); }
        self.photos_unlocked()?;
        let p = photos(self)?;
        let (item, part) = {
            let (lib, shown) = (p.read(), self.hidden_open());
            let item = lib.get(&id(action)?, shown).ok_or("no such photo")?.clone();
            let part = action["what"].as_str().and_then(photos_live::of).map(|o| photos_live::source(&lib, &item, o, shown)).transpose()?.flatten();
            (item, part)
        };
        if action["what"] == "gif" { return photos_live::gif(&item, action); }
        if let Some(s) = part { let file = fetch_original()(self, &s.at)?; return Ok((s.name.clone(), photos_live::made(&s, file)?)); }
        let edits = whole_edit(self, &item)?;
        let (_, original) = self.photos_original(action)?;
        if action["what"] == "corrected" { return Ok((crate::photos_copy::name(&item), crate::photos_copy::copy(&item, &original)?)); }
        as_shown(self, &item, edits, original)
    }

    /// The name alone, for the question where it goes: at once, before the
    /// photo is read. Refused here where it is more than a phone can hand on
    fn photos_download_name(&self, action: &Value) -> Result<String, String> {
        self.photos_unlocked()?;
        if action["collage"].is_string() { return crate::photos_collage::file_name(self, action); }
        let p = photos(self)?.read();
        let i = p.get(&id(action)?, self.hidden_open()).ok_or("no such photo")?;
        if action["what"] == "corrected" { return Ok(crate::photos_copy::name(i)); }
        if action["what"] == "gif" { return Ok(photos_live::gif_name(&i.name)); }
        if let Some(s) = action["what"].as_str().and_then(photos_live::of).map(|o| photos_live::source(&p, i, o, self.hidden_open())).transpose()?.flatten() { return Ok(s.name); }
        if action["what"] != "original" && shown_as(i).is_some() && !commonty_photos_core::motion::shows(i.edits.as_ref()) { return Ok(edited_name(&i.name)); }
        if cfg!(target_os = "android") && i.bytes > MOST_ON_A_PHONE { return Err(TOO_LARGE_ON_A_PHONE.into()); }
        Ok(i.name.clone())
    }

    /// A photo's original, byte for byte, and its name.
    fn photos_original(&self, action: &Value) -> Result<(String, Vec<u8>), String> {
        self.photos_original_from(action, fetch_original())
    }

    fn photos_original_from(&self, action: &Value, fetch: Fetch) -> Result<(String, Vec<u8>), String> {
        self.photos_unlocked()?;
        let p = photos(self)?;
        let i = id(action)?;
        // the library is let go before the file is read: it may come from a box
        let (name, at) = {
            let lib = p.read();
            let shown = self.hidden_open();
            (lib.get(&i, shown).ok_or("no such photo")?.name.clone(), lib.original_at(&i, shown)?)
        };
        let bytes = fetch(self, &at)?;
        Ok((name, bytes))
    }

    /// Several photos, with their edits, into a folder the person picked (an album, or what
    /// is selected in it), behind the window. Nothing there is written over.
    /// How many there are to save.
    #[cfg(not(target_os = "android"))]
    fn photos_download_start(&self, action: &Value, folder: PathBuf) -> Result<usize, String> {
        self.photos_download_from(action, folder, fetch_original())
    }

    #[cfg(not(target_os = "android"))]
    fn photos_download_from(&self, action: &Value, folder: PathBuf, fetch: Fetch) -> Result<usize, String> {
        self.photos_unlocked()?;
        let p = photos(self)?;
        let ids = {
            // with its film, but of one with edits: that would show what they hide
            let lib = p.read();
            let with = |i: [u8; 32]| { let film = if lib.get(&i, true).is_some_and(|x| commonty_photos_core::motion::shows(x.edits.as_ref())) { lib.library().parts(&i) } else { Vec::new() }; std::iter::once(i).chain(film) };
            checked(&lib, action, self.hidden_open())?.into_iter().flat_map(with).collect::<Vec<_>>()
        };
        let total = ids.len();
        let slot = self.this_sitting().and_then(|s| s.memory(|d: &mut Downloads| d.0.clone())).ok_or("locked")?;
        let job = Arc::new(Mutex::new(Job { total, running: true, ..Job::default() }));
        {
            let mut now = slot.lock().unwrap_or_else(|e| e.into_inner());
            if now.as_ref().is_some_and(|j| j.lock().unwrap_or_else(|e| e.into_inner()).running) { return Err("a download is already going".into()); }
            *now = Some(job.clone());
        }
        self.behind("photos", move |s| download(s, &p, &ids, &folder, fetch, &job));
        Ok(total)
    }

    #[cfg(not(target_os = "android"))]
    fn photos_download_state(&self) -> Result<Value, String> {
        self.photos_unlocked()?;
        let job = self.this_sitting().and_then(|s| s.memory(|d: &mut Downloads| d.0.clone())).ok_or("locked")?;
        let job = job.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let j = job.map(|j| j.lock().unwrap_or_else(|e| e.into_inner()).clone()).unwrap_or_default();
        Ok(json!({ "running": j.running, "stopped": j.stopped, "total": j.total, "done": j.done, "saved": j.done - j.failed.len(), "failed": j.failed }))
    }

    /// No more of it: the file being fetched is not written either.
    #[cfg(not(target_os = "android"))]
    fn photos_download_stop(&self) -> Result<Value, String> {
        self.photos_unlocked()?;
        let slot = self.this_sitting().and_then(|s| s.memory(|d: &mut Downloads| d.0.clone())).ok_or("locked")?;
        if let Some(job) = slot.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let mut j = job.lock().unwrap_or_else(|e| e.into_inner());
            if j.running { j.running = false; j.stopped = true; }
        }
        Ok(json!({ "ok": true }))
    }

    /// Files the person picked, added one by one: at most one is held whole,
    /// a large one is read in parts
    fn photos_add_picked(&self, files: Vec<Picked>) -> Result<Value, String> {
        self.photos_unlocked()?;
        let mut results = Vec::new();
        for file in files {
            let name = file.name.clone();
            // one that fails says so by its name, and the next is tried
            match added_whatever_answers(self, || to_bring(file.clone(), "added").map_err(|e| e.to_string())) {
                Err(error) => results.push(not_added(&name, &error)),
                Ok(added) => results.push(added_json(&name, &added)),
            }
        }
        Ok(json!(results))
    }

    /// Files held whole, added to the library (the live check and the
    /// end-to-end tests)
    fn photos_add(&self, files: Vec<(String, Vec<u8>, i64)>) -> Result<Value, String> {
        self.photos_unlocked()?;
        let up = |(name, bytes, modified): &(String, Vec<u8>, i64)| Bring::Whole(Upload { name: name.clone(), bytes: bytes.clone(), from: Some("added".into()), modified: *modified, given: Default::default() });
        let (added, away) = self.photos_bring(files.iter().map(up).collect())?;
        let one = |(f, (a, ..)): (&(String, Vec<u8>, i64), (Added, _, _))| match a {
            Added::Failed(_) if away => added_whatever_answers(self, || Ok(up(f))).map(|a| added_json(&f.0, &a)),
            a => Ok(added_json(&f.0, &a)),
        };
        files.iter().zip(added).map(one).collect::<Result<Vec<_>, _>>().map(|a| json!(a))
    }

    /// The tiles of the month the window opened or asked for, fetched
    /// behind its answer (`open`, `month`): what the screen draws next.
    fn photos_prefetch(&self, action: &Value) {
        let Ok(p) = photos(self) else { return };
        let lib = p.read();
        let shown = self.hidden_open();
        let Ok(v) = view(action) else { return };
        let month = match action["month"].as_u64().and_then(|m| u32::try_from(m).ok()) {
            Some(m) => m,
            None => match lib.summary(v, shown).first() { Some(m) => m.month, None => return },
        };
        let size = if action["dpr"].as_f64().unwrap_or(1.0) > 1.5 { Size::Grid2x } else { Size::Grid };
        lib.prefetch(&Store(self), size, month);
        drop(lib);
        if let Ok(o) = opened(self) { crate::photos_glance::pass(self, &o.lib, &o.parts.of::<Glances>()); crate::photos_memories::pass(self, &o.lib, &o.looking); crate::photos_similar::pass(self, &o.lib, &o.parts.of::<crate::photos_similar::Looks>(), || o.parts.of::<Glances>().quiet()); }
    }

    /// The window's Photos requests. Hidden photos ask the device's own
    /// check first (photos.md, Browsing), as the window cannot.
    fn photos(&self, action: &Value) -> Result<Value, String> {
        self.photos_unlocked()?;
        let p = photos(self)?;
        let b = Store(self);
        let what = action["do"].as_str().ok_or("say what to do")?;
        if what.starts_with("shared") {
            drop(p);
            return self.photos_shared(action);
        }
        if what.starts_with("compare") {
            return crate::photos_compare::asked(self, &p, &opened(self)?.compared, what, action);
        }
        if matches!(what, "series" | "stand") { return crate::photos_series::asked(self, &p, &parts(self)?.of::<crate::photos_similar::Looks>(), what, action, |l, i| l.get(i, false).map(|x| entry(l, &commonty_photos_core::library::entry(x)))); }
        if what.starts_with("clean") { return crate::photos_clean::asked(self, &p.read(), &parts(self)?.of::<crate::photos_similar::Looks>(), what, action); }
        if what == "similar" { return Ok(crate::photos_similar::groups(&parts(self)?.of::<crate::photos_similar::Looks>(), &p.read())); }
        if what == "refresh" {
            crate::photos_after::refresh(self, &p)?;
            return Ok(json!({ "ok": true }));
        }
        if what.starts_with("collage") || what.starts_with("sticker") { return crate::photos_collage::asked(self, what, action); }
        if what == "markCovers" { return crate::photos_markup::covers(self, &p, &id(action)?, &action["recipe"]); }
        let shown = self.hidden_open();
        if what == "ahead" {
            // the photos on screen and near it, to fit to the viewer first
            let ids: Vec<String> = action["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str())
                .filter(|x| commonty_photos_core::fingerprint::parse(x).is_some()).map(str::to_string).take(200).collect()).unwrap_or_default();
            let size = action["fit"].as_str().and_then(fit_size);
            opened(self)?.fitted.ahead(&ids, size);
            return Ok(json!({ "ok": true }));
        }
        if what == "deep" || what == "pixels" {
            // the person zoomed in: the original, from this device or read
            // from the boxes, decoded for its pieces ("/<token>/d/...")
            let i = id(action)?;
            let at = p.read().original_at(&i, shown)?;
            let o = opened(self)?;
            // the viewer's with the photo's edits, the editor's without
            let edit = action["edit"].as_i64();
            let under = edit.map_or(i, |e| with_edits_id(&i, e));
            let deep = o.deep.of(&under, || {
                    let item = p.read().get(&i, shown).cloned().ok_or("no such photo")?;
                    let original = commonty_photos_store::library::read_original(&b, &at)?;
                    match edit.and_then(|_| saved_edit(self, &item)) {
                        Some(r) => commonty_photos_render::Deep::edited_with(&original, &r, &commonty_photos_store::stickers::On { b: &b, shelf: self }),
                        None => commonty_photos_render::Deep::open(&original),
                    }
                },
                || p.read().check(&[i], self.hidden_open()).is_ok())?;
            let (width, height) = deep.size();
            if what == "pixels" {
                // the eyedropper's: a square of the photo's own pixels, in the
                // colours the editor's adjustments give them
                use base64::Engine;
                let n = |k: &str| action[k].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("say which pixels");
                let look: commonty_photos_core::recipe::Recipe = action.get("look").map_or(Ok(Default::default()), |l| serde_json::from_value(l.clone())).map_err(|_| "an edit with a bad adjustment")?;
                look.check()?;
                let (w, h, rgb) = deep.pixels(n("x")?, n("y")?, &look)?;
                return Ok(json!({ "width": width, "height": height, "w": w, "h": h, "rgb": base64::engine::general_purpose::STANDARD.encode(rgb) }));
            }
            return Ok(json!({ "width": width, "height": height }));
        }
        if matches!(what, "look" | "graph" | "auto") {
            // the editor's picture through its tools, for the address
            // "/<token>/l/<number>/<id>"
            let (i, o) = (id(action)?, opened(self)?);
            let r = recipe(&action["recipe"])?.unwrap_or_default();
            return o.parts.of::<Looks>().ask(what, &i, &r, action, || {
                    let lib = p.read();
                    let item = lib.get(&i, shown).ok_or("no such photo")?.clone();
                    let at = lib.original_at(&i, shown)?;
                    drop(lib);
                    crate::photos_types::for_editor(&item.name, (item.width, item.height),
                        || commonty_photos_store::library::read_original(&b, &at), || p.read().image(&b, Size::Screen, &i, shown))
                },
                || p.read().check(&[i], self.hidden_open()).is_ok());
        }
        if let Some(r) = crate::photos_select::window(self, what, action, shown) { return r; }
        if let Some(r) = crate::photos_portrait::window(self, what, action, shown) { return r; }
        if matches!(what, "colours" | "colourUsed" | "colourSave" | "colourForget") {
            // the editor's, a record of its own: the library is not held for it
            use commonty_photos_store::colours::{self, Change};
            let color = || action["color"].as_str().ok_or("say which colour");
            let c = match what {
                "colours" => colours::read(&b),
                "colourUsed" => colours::change(&b, &Change::Used(color()?))?,
                "colourSave" => colours::change(&b, &Change::Save { color: color()?, name: action["name"].as_str().ok_or("say its name")? })?,
                _ => colours::change(&b, &Change::Forget(color()?))?,
            };
            return Ok(json!({ "recent": c.recent, "saved": c.saved }));
        }
        if what == "crop" {
            // the editor's: an edit not saved yet, corrected by lines
            let i = id(action)?;
            let lib = p.read();
            let item = lib.get(&i, shown).cloned().ok_or("no such photo")?;
            let seen = commonty_photos_render::Looked::new((item.width, item.height), || lib.image(&b, Size::Screen, &i, shown));
            return crate::photos_crop::crop(action, &seen);
        }
        if what.starts_with("memor") { return crate::photos_memories::ask(self, action); }
        if what.starts_with("people") || what.starts_with("person") { return crate::photos_people::ask(self, what, action); }
        if what == "looked" { return crate::photos_by_look::state(self); }
        if let "switches" | "switch" = what { return crate::photos_switches::ask(self, action); }
        // the looks, this photo through each, and another's colours
        if what == "filters" { return crate::photos_filters::window(self, action, shown); }
        if what == "trim" { return crate::photos_trim::window(self, action, shown); }
        if what == "like" { return crate::photos_like::window(self, action, shown); }
        if what == "edits" {
            // its saved edits whole, for the editor to open on
            let (i, draft) = {
                let lib = p.read();
                let i = lib.get(&id(action)?, shown).ok_or("no such photo")?.clone();
                let draft = photos_draft::of(&lib, &i.id);
                (i, draft)
            };
            let mut d = json!(commonty_photos_store::marks::read(&b, &i)?);
            // the photo it is a copy of, and the albums it is in: where Save saves
            if let Some(of) = commonty_photos_core::copies::original_of(&i) { d["of"] = json!(hex::encode(of)); }
            d["albums"] = json!(p.read().albums_shown(shown).into_iter().filter(|(_, _, items)| items.contains(&i.id)).map(|(k, name, _)| json!({ "id": k, "name": name })).chain(crate::photos_copies::albums_of(self, &i.id)).collect::<Vec<_>>());
            match draft {
                Ok(draft) => d["draft"] = json!(draft),
                Err(e) => d["unread"] = json!(e),
            }
            return Ok(d);
        }
        if what == "copy" {
            // what the editor made of it, saved as a new photo beside it
            let (i, r) = (id(action)?, recipe(&action["recipe"])?.ok_or("there is no edit to save")?);
            let (theirs, own) = crate::photos_copies::shared_of(&action["albums"]);
            let albums = own.iter().map(|a| album_id(&json!({ "album": a }))).collect::<Result<Vec<_>, _>>()?;
            let mut said = crate::photos_saved::copy(self, &i, &r, &albums, shown)?;
            crate::photos_copies::file(self, &theirs, &mut said);
            if let Err(e) = photos_draft::saved(&p.read(), &i, Some(&r)) { eprintln!("photos: a saved draft stays: {e}"); }
            return Ok(said);
        }
        if what == "draft" {
            // the editor's work so far, or none of it left: a save on its way
            // keeps it waiting for nothing
            let i = id(action)?;
            let lib = p.read();
            lib.get(&i, shown).ok_or("no such photo")?;
            let draft = recipe(&action["recipe"])?.map(|r| Ok::<_, String>((r, recipe(&action["over"])?))).transpose()?;
            photos_draft::keep(&lib, &i, draft)?;
            return Ok(json!({ "ok": true }));
        }
        if what == "words" {
            // the text read in it, each line with its place (photos_words.rs); of many, the line a search found each by
            if action["ids"].is_array() { return Ok(crate::photos_words::said(self, &p, &checked(&p.read(), action, shown)?, action["find"].as_str().unwrap_or_default())); }
            let i = p.read().get(&id(action)?, shown).ok_or("no such photo")?.clone();
            return Ok(crate::photos_words::asked(self, &i, action));
        }
        if what == "shot" {
            // how it was taken, as its details are looked at: read from the
            // original, on this device or the boxes, the library let go
            let i = id(action)?;
            let at = p.read().original_at(&i, shown)?;
            return Ok(json!(commonty_photos_core::exif::shot(&commonty_photos_store::library::read_original(&b, &at)?)));
        }
        if what == "deepDone" {
            // left, or another photo shown: its memory is let go
            let i = id(action)?;
            let (o, edit) = (opened(self)?, action["edit"].as_i64());
            o.deep.leave(&edit.map_or(i, |e| with_edits_id(&i, e)));
            if edit.is_none() { o.parts.of::<Looks>().leave(&i); crate::photos_select::leave(self, Some(&i)); crate::photos_portrait::leave(self, Some(&i)); }
            return Ok(json!({ "ok": true }));
        }
        let reading = what == "open" && first_read(self, &opened(self)?)?;
        // a search, or a person's photos
        let of = action["view"].as_str();
        let somebody = of.and_then(crate::photos_people::viewed);
        if let (Some(typed), "open" | "month") = (of.and_then(photos_search::typed).or(somebody), what) {
            let found = if somebody.is_some() { (crate::photos_people::found(self, typed)?, Vec::new()) } else { found(self, &p, typed, action["today"].as_i64(), what == "open")? };
            let lib = p.read();
            // one hidden or put in Trash since is not shown
            let month = |m: u32| entries(&lib, None, found.0.iter().filter(|(of, _)| of.0 == m).filter_map(|(_, i)| lib.get(i, false)).filter(|i| !i.hidden && i.trashed.is_none())
                .map(commonty_photos_core::library::entry).collect::<Vec<_>>().iter());
            if what == "month" {
                return Ok(json!(month(action["month"].as_u64().and_then(|m| u32::try_from(m).ok()).ok_or("say which month")?)));
            }
            let months = days::months(found.0.iter().map(|f| f.0));
            return Ok(json!({ "token": opened(self)?.token, "reading": reading, "summary": summed(&months),
                "first": months.first().map(|m| json!({ "month": m.month, "entries": month(m.month) })),
                "suggest": found.1.iter().map(|(what, name, search, n)| json!({ "what": what, "name": name, "search": search, "count": n })).collect::<Vec<_>>() }));
        }
        // the town most of each day's photos are from, asked once the grid stands
        if what == "dayTowns" {
            let lib = p.read();
            let of: Vec<[u8; 32]> = match action["view"].as_str().and_then(photos_search::typed) {
                Some(typed) => { drop(lib); let f = found(self, &p, typed, None, false)?.0; f.iter().map(|x| x.1).collect() }
                None => lib.listed(view(action)?, shown).into_iter().map(|x| x.1).collect(),
            };
            let lib = p.read();
            return Ok(json!(crate::photos_towns::of_days(of.iter().filter_map(|i| lib.get(i, shown)))));
        }
        if matches!(what, "open" | "session" | "summary" | "month" | "named" | "details" | "albums" | "album" | "places" | "trashKept") {
            let lib = p.read();
            checked(&lib, action, shown)?;
            return match what {
                "session" => Ok(json!({ "token": opened(self)?.token })),
                // the timeline's first screen in one call: token, months and
                // the newest month's photos, from this device's records alone;
                // the month's tiles are fetched behind it (`photos_prefetch`)
                "open" => {
                    let v = view(action)?;
                    let months = days::of(&lib, v, shown).1;
                    let first = months.first().map(|m| json!({ "month": m.month, "entries": entries(&lib, Some(v), days::month(&lib, v, m.month, shown).iter()) }));
                    let answer = json!({ "token": opened(self)?.token,
                        "summary": months_of(&lib, v, &months), "first": first, "reading": reading });
                    settle(self, &lib);
                    Ok(answer)
                }
                "summary" => { let v = view(action)?; Ok(months_of(&lib, v, &days::of(&lib, v, shown).1)) }
                "month" => {
                    let month = action["month"].as_u64().and_then(|m| u32::try_from(m).ok()).ok_or("say which month")?;
                    let v = view(action)?;
                    Ok(json!(entries(&lib, Some(v), days::month(&lib, v, month, shown).iter())))
                }
                // for Files: every photo of the timeline by a name a person
                // reads, never a hidden one, whether Hidden is open or not
                "named" => Ok(json!(crate::photos_named::named(lib.timeline()).into_iter().map(|(name, i)| json!({ "id": hex::encode(i.id), "name": name,
                    "size": i.bytes, "time": i.taken, "media": i.media, "w": i.width, "h": i.height })).collect::<Vec<_>>())),
                "trashKept" => Ok(json!({ "days": lib.trash_days() })),
                "details" => {
                    let i = lib.get(&id(action)?, shown).ok_or("no such photo")?;
                    let mut d = json!(i);
                    d["sure"] = json!(commonty_photos_core::dates::date(i).sure as u8);
                    d["near"] = json!(i.place.as_ref().and_then(|p| photos_dates::named(&crate::towns::towns(self), p.lat, p.lon).map(str::to_string)));
                    d["inFile"] = crate::photos_copy::in_file(i, &|lat, lon| photos_dates::named(&crate::towns::towns(self), lat, lon).map(str::to_string));
                    Ok(d)
                }
                // [id, lat, lon, taken, month] each, for the map's clusters and
                // the month a photo opened from it stands in
                "places" => Ok(json!(lib.places().iter().map(|(i, lat, lon, t)| { let x = lib.get(i, false); json!([hex::encode(i), lat, lon, t, x.map(|x| commonty_photos_core::library::entry(x).month()), x.and_then(shown_as)]) }).collect::<Vec<_>>())),
                "album" => album_view(&lib, &album_id(action)?, shown),
                _ => Ok(json!(lib.albums_shown(shown).iter().map(|(k, name, items)| album_card(&lib, k, name, items, shown)).collect::<Vec<_>>())),
            };
        }
        // when and where photos were taken, corrected (photos_dates.rs)
        if matches!(what, "datesPlan" | "datesSet") {
            let ids = checked(&p.read(), action, shown)?;
            return if what == "datesPlan" { photos_dates::plan(self, &p.read(), &ids, &action["change"], shown) } else { photos_dates::set(self, &p, &ids, &action["change"], shown, "") };
        }
        if what == "datesDoubted" { return Ok(photos_dates::doubted(self, &p.read(), action["rows"].as_bool() == Some(true), action["from"].as_u64().unwrap_or(0) as usize)); }
        if what == "towns" { return Ok(photos_dates::towns(self, action["text"].as_str().unwrap_or_default())); }
        if what == "datesUndo" { return photos_dates::undo(self, &p, action["undo"].as_u64().ok_or("say what to undo")?, "", &|_, _| true); }
        if what == "emptyTrash" {
            let gone = crate::photos_after::around(self, &p, || p.purge(&b, commonty_app_device::device::now() as i64, true, shown))?;
            return Ok(json!({ "gone": gone }));
        }
        // (it asks no more of the library than any other file that is added)
        if what == "moment" {
            let up = || photos_live::moment(p.read().get(&id(action)?, shown).ok_or("no such photo")?, action);
            let name = up()?.name;
            return match added_whatever_answers(self, || up().map(Bring::Whole))? { Added::Failed(e) => Err(e), a => Ok(added_json(&name, &a)) };
        }
        let deleted = opened(self)?.deleted;
        // one thing to many photos, and what takes the last back (photos_many.rs,
        // photos_undo.rs): each answers with the word its own undoing needs
        if matches!(what, "many" | "undo") {
            let now = commonty_app_device::device::now() as i64;
            let (done, did, with) = if what == "undo" {
                let word = action["of"].as_str().ok_or("say what to take back")?;
                let (back, ids) = photos_undo::take(self, word)?;
                let did = photos_many::each(self, &p, back, &ids, now);
                if did.error.is_some() { photos_undo::left(self, word, back, ids.into_iter().filter(|i| !did.changed.contains(i)).collect()); }
                (back, did, None)
            } else {
                let ids = checked(&p.read(), action, shown)?;
                let what = photos_many::What::of(action["what"].as_str().unwrap_or_default(), action["on"].as_bool().unwrap_or(true))?;
                (what, photos_many::many(self, &p, what, &ids, now, shown)?, action["with"].as_str())
            };
            let undo = photos_undo::did(self, done.back(), &did.changed, with);
            return Ok(json!({ "changed": did.changed.iter().map(hex::encode).collect::<Vec<_>>(), "error": did.error, "undo": undo }));
        }
        if matches!(what, "hide" | "trash" | "restore") {
            // one is many of one
            let what = photos_many::What::of(what, action["on"].as_bool().unwrap_or(true))?;
            let did = photos_many::many(self, &p, what, &[id(action)?], commonty_app_device::device::now() as i64, shown)?;
            return did.error.map_or_else(|| Ok(json!({ "ok": true })), Err);
        }
        let mut lib = p.write();
        let ids = checked(&lib, action, shown)?;
        match what {
            "favourite" | "caption" => {
                let i = id(action)?;
                let on = action["on"].as_bool().unwrap_or(true);
                let now = commonty_app_device::device::now() as i64;
                let caption = action["text"].as_str().map(str::to_string);
                if what == "hide" && !on { crate::photos_collage::may_show(&lib, &b, &i)?; }
                lib.change(&b, &i, now, |l| match what {
                    "favourite" => l.favourite(&i, on),
                    _ => l.caption(&i, caption),
                })?;
                Ok(json!({ "ok": true }))
            }
            "edit" => {
                let i = id(action)?;
                // (put into one on another device while the editor was open)
                if lib.get(&i, shown).is_some_and(|it| commonty_photos_core::copies::original_of(it).is_some() && crate::photos_saved::anew(&lib, it)) { return Err("this copy is in an album by now: open it again to save one more".into()); }
                let (now, r) = (commonty_app_device::device::now() as i64, recipe(&action["recipe"])?);
                // `seen`: every edit the editor has shown; `instead`: those of
                // another device this one was chosen over
                let all = |of: &str| -> Result<Vec<_>, String> { Ok(action[of].as_array().into_iter().flatten().map(recipe).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect()) };
                if let Some(asked) = lib.edit_over(&b, &i, now, r.clone(), recipe(&action["over"])?, &all("seen")?, &all("instead")?)? { return Ok(json!({ "changed": true, "there": asked.there, "unseen": asked.unseen })); }
                // saved: its draft that cannot be taken away now is offered again, no more
                if let Err(e) = photos_draft::saved(&lib, &i, r.as_ref()) { eprintln!("photos: a saved draft stays: {e}"); }
                // which edits it shows with now (`entry`)
                Ok(json!({ "ok": true, "edit": lib.library().get(&i).and_then(shown_as) }))
            }
            "motion" => photos_live::set(&mut lib, &b, &id(action)?, commonty_app_device::device::now() as i64, &action["set"]),
            "trashDays" => {
                let days = action["days"].as_u64().and_then(|d| u32::try_from(d).ok()).ok_or("say how many days")?;
                lib.set_trash_days(&b, days)?;
                Ok(json!({ "ok": true }))
            }
            // what a delete took, back (kept while this sitting lasts)
            "albumRestore" => {
                let album = album_id(action)?;
                let deleted = || deleted.lock().unwrap_or_else(|e| e.into_inner());
                let was = deleted().get(&album).cloned().ok_or("that album is gone")?;
                lib.album_restore(&b, &album, was)?;
                // only once it is back: a restore that failed can be tried again
                deleted().remove(&album);
                Ok(json!({ "ok": true }))
            }
            "albumNew" | "albumAdd" | "albumRemove" | "albumDelete" | "albumOrder" | "albumDiscard" => {
                let album = album_id(action)?;
                // what a delete may depend on is what is stored, not a page's list
                let stored = || Blobs::get(&b, &format!("photos/a/{album}")).ok().and_then(|x| serde_json::from_slice::<commonty_photos_core::library::Album>(&x).ok());
                // a new album left alone: it goes only if nothing was done to it
                if what == "albumDiscard" {
                    let untouched = lib.album_kept(&album).is_some_and(|(_, d)| d == Default::default())
                        && stored().is_some_and(|a| a.items.is_empty() && action["name"] == a.name.as_str());
                    if untouched { lib.album(&b, &album, |l| { l.albums.remove(&album); Ok(()) })?; }
                    return Ok(json!({ "discarded": untouched }));
                }
                // shared, and given up only if every photo in it went along
                if let ("albumDelete", Some(shared)) = (what, action["shared"].as_array()) {
                    let gone: std::collections::HashSet<&str> = shared.iter().filter_map(Value::as_str).collect();
                    let kept = stored().ok_or("no such album")?.items.iter().filter(|i| !gone.contains(hex::encode(i).as_str())).count();
                    if kept > 0 { return Ok(json!({ "kept": kept })); }
                }
                let was = (what == "albumDelete").then(|| lib.album_kept(&album)).flatten();
                let entries = ids.clone();
                let name = action["name"].as_str().unwrap_or("").to_string();
                let now = commonty_app_device::device::now() as i64;
                let wrote = lib.album(&b, &album, |l| match what {
                    "albumNew" => l.album_new(&album, &name, now),
                    "albumAdd" => l.album_add(&album, &entries),
                    "albumRemove" => l.album_remove(&album, &entries),
                    "albumOrder" => l.album_order(&album, &entries),
                    _ => { l.albums.remove(&album); Ok(()) }
                });
                // kept as soon as the album is gone, though what follows failed
                if let Some(was) = was.filter(|_| lib.album_kept(&album).is_none()) { deleted.lock().unwrap_or_else(|e| e.into_inner()).insert(album.clone(), was); }
                wrote?;
                if what == "albumOrder" { lib.album_details(&b, &album, |d| d.by_hand = true)?; }
                Ok(json!({ "ok": true }))
            }
            // its name, description, cover and kind of order: what is given
            "albumEdit" => {
                let album = album_id(action)?;
                // all of it is checked first: nothing is half done
                let has = lib.library().albums.get(&album).ok_or("no such album")?;
                if action["name"].as_str().is_some_and(|n| n.trim().is_empty() || n.len() > 256) { return Err("an album needs a name".into()); }
                if action["cover"].as_str().is_some_and(|c| !has.items.iter().any(|i| hex::encode(i) == c)) { return Err("that photo is not in the album".into()); }
                if let Some(name) = action["name"].as_str() {
                    lib.album(&b, &album, |l| l.album_rename(&album, name))?;
                }
                let about: Option<String> = action["about"].as_str().map(|t| t.chars().take(1000).collect());
                let cover = action["cover"].as_str().map(str::to_string);
                let by_hand = action["manual"].as_bool();
                if about.is_some() || cover.is_some() || by_hand.is_some() {
                    lib.album_details(&b, &album, |d| {
                        if let Some(about) = about { d.about = about; }
                        if cover.is_some() { d.cover = cover; }
                        if let Some(by_hand) = by_hand { d.by_hand = by_hand; }
                    })?;
                }
                Ok(json!({ "ok": true }))
            }
            _ => Err("not a Photos request".into()),
        }
    }

    /// A picture for the `photo:` scheme: "/<token>/g/<id>", ".../g2/<id>",
    /// ".../s/<id>", or ".../v/<w>x<h>/<id>" (the screen picture fitted in
    /// that many device pixels), with its type and whether the
    /// window may keep it (never a hidden photo's). The token is this
    /// opening's: after a lock no address works.
    fn photo_bytes(&self, path: &str) -> Result<(Vec<u8>, &'static str, bool), String> {
        self.photos_unlocked()?;
        let mut parts = path.trim_start_matches('/').splitn(3, '/');
        let o = opened(self)?;
        if parts.next() != Some(o.token.as_str()) { return Err("no such picture".into()); }
        let kind = parts.next().unwrap_or_default();
        let rest = parts.next().unwrap_or_default();
        // a shared album's: never hidden, kept like any shown photo's
        if kind == "a" { return Ok((self.photo_shared_bytes(rest)?, "image/jpeg", true)); }
        // the map's vector tiles: public data, kept by the window
        if kind == "t" { return Ok((crate::map::tile(self, rest)?, "application/x-protobuf", true)); }
        if kind == "w" { return Ok((crate::map::world_tile(rest)?, "application/x-protobuf", true)); }
        if kind == "f" { return Ok((crate::map::glyph(self, rest)?, "application/x-protobuf", true)); }
        // a view's photos in 16 colours each: refused for Hidden, never kept
        if kind == "gl" {
            let v = view(&json!({ "view": rest }))?;
            return Ok((o.parts.of::<Glances>().view(&o.lib.read(), v)?, "application/octet-stream", false));
        }
        if kind == "l" {
            // the editor's look of that number: never kept by the window
            let (n, name) = rest.split_once('/').ok_or("no such picture")?;
            let (i, _) = named(name).ok_or("no such picture")?;
            o.lib.read().check(&[i], self.hidden_open())?;
            let file = n.parse().ok().and_then(|n| o.parts.of::<Looks>().file(&i, n)).ok_or("no such picture")?;
            return Ok((file.to_vec(), "image/bmp", false));
        }
        o.parts.of::<Glances>().asked();
        if kind == "d" {
            // a piece of the photo zoomed into: "<level>/<column>-<row>/<id>"
            let mut at = rest.splitn(3, '/');
            let level = at.next().and_then(|l| l.parse().ok()).ok_or("no such picture")?;
            let (c, r) = at.next().and_then(|p| p.split_once('-')).and_then(|(c, r)| Some((c.parse().ok()?, r.parse().ok()?))).ok_or("no such picture")?;
            let (i, edit) = at.next().and_then(named).ok_or("no such picture")?;
            o.lib.read().check(&[i], self.hidden_open())?;
            let under = edit.map_or(i, |e| with_edits_id(&i, e));
            let held = o.deep.held(&under).or_else(|| o.compared.held(&under)).ok_or("no such picture")?;
            return Ok((held.piece(level, c, r)?, "image/jpeg", false));
        }
        if kind == "gs" {
            // a screen of tiles as one small picture, "<id>-<id>-...": refused
            // whole if any is not shown now; never kept
            let ids: Vec<[u8; 32]> = rest.split('-').take(commonty_photos_render::SHEET_MOST + 1)
                .map(|n| named(n).map(|(i, _)| i)).collect::<Option<_>>().ok_or("no such picture")?;
            if ids.len() > commonty_photos_render::SHEET_MOST { return Err("no such picture".into()); }
            let shown = self.hidden_open();
            o.lib.read().check(&ids, shown)?;
            let tiles: Vec<_> = ids.iter().map(|i| tile(self, &o.lib, Size::Grid, i, shown).ok()).collect();
            return Ok((commonty_photos_render::sheet(&tiles)?, "image/jpeg", false));
        }
        let (size, fitted, id) = match kind {
            "g" => (Size::Grid, None, rest),
            "g2" => (Size::Grid2x, None, rest),
            "s" => (Size::Screen, None, rest),
            "v" => {
                let (dims, id) = rest.split_once('/').ok_or("no such picture")?;
                (Size::Screen, Some(fit_size(dims).ok_or("no such picture")?), id)
            }
            _ => return Err("no such picture".into()),
        };
        let (i, _) = named(id).ok_or("no such picture")?;
        let shown = self.hidden_open();
        let (keep, item) = {
            let lib = o.lib.read();
            lib.check(&[i], shown)?;
            (lib.cacheable(&i), lib.get(&i, shown).cloned().ok_or("no such picture")?)
        };
        let screen = |size| o.lib.image(&Store(self), size, &i, shown);
        // the screen's picture ("s") is the editor's, as it was taken
        let whole = |size| with_edits(self, &item, screen(size)?);
        let id = shown_as(&item).map_or(hex::encode(i), |e| format!("{}.{e}", hex::encode(i)));
        match fitted {
            // a hidden photo's fitted picture is made each time, never kept
            Some(fit) if keep => Ok((o.fitted.get(&id, fit, whole)?.to_vec(), "image/jpeg", keep)),
            Some(fit) => Ok((commonty_photos_render::fit(&whole(crate::photos_fit::from_size(fit))?, fit.0, fit.1)?, "image/jpeg", keep)),
            None if size == Size::Screen => Ok((screen(size)?, "image/jpeg", keep)),
            None => Ok((tile(self, &o.lib, size, &i, shown)?, "image/jpeg", keep)),
        }
    }
    /// The opening seconds of the videos among these photos, kept on this
    /// device ahead of their opening (the window's "ahead"; slow, so the
    /// command calls it off the window's call).
    fn photos_warm_videos(&self, action: &Value) {
        let Ok(o) = opened(self) else { return };
        let ids: Vec<[u8; 32]> = action["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().and_then(commonty_photos_core::fingerprint::parse)).take(200).collect()).unwrap_or_default();
        for i in ids {
            if self.photos_unlocked().is_err() { return; }
            let lib = o.lib.read();
            if lib.get(&i, false).is_some_and(|e| e.media == 1) { let _ = lib.video_head(&Store(self), &i, false); }
        }
    }

    fn video_bytes(&self, path: &str, start: u64, len: u64) -> Result<Played, String> {
        self.photos_unlocked()?;
        let mut parts = path.trim_start_matches('/').splitn(3, '/');
        let o = opened(self)?;
        if parts.next() != Some(o.token.as_str()) { return Err("no such video".into()); }
        match parts.next() {
            Some("m") => {}
            // a shared album's: "/<token>/a/<album>/m/<id>"
            Some("a") => return self.shared_video(parts.next().unwrap_or_default(), start, len),
            _ => return Err("no such video".into()),
        }
        let i = commonty_photos_core::fingerprint::parse(parts.next().unwrap_or_default()).ok_or("no such video")?;
        let shown = self.hidden_open();
        let lib = o.lib.read();
        let (bytes, total) = lib.film_range(&Store(self), &i, shown, start, len)?;
        if bytes.is_empty() { return Err("nothing there".into()); }
        Ok(Played { bytes, start, total })
    }
}

// A photo in an address: its id, and after a dot which of its edits
pub(crate) fn named(n: &str) -> Option<([u8; 32], Option<i64>)> {
    let (id, edit) = n.split_once('.').map_or((n, None), |(i, e)| (i, Some(e)));
    Some((commonty_photos_core::fingerprint::parse(id)?, edit.map(str::parse).transpose().ok()?))
}

// A photo in the grid. One with edits is drawn from its screen picture where
// that is here, so a small part of it cut out is still sharp, else from its tile
pub(crate) fn tile(device: &Device, lib: &Shared, size: Size, i: &[u8; 32], shown: bool) -> Result<Vec<u8>, String> {
    let (item, larger) = {
        let lib = lib.read();
        let item = lib.get(i, shown).cloned().ok_or("no such picture")?;
        let larger = shown_as(&item).and_then(|_| lib.screen_local(i, Size::Half));
        (item, larger)
    };
    let small = || lib.image(&Store(device), size, i, shown);
    if shown_as(&item).is_none() { return small(); }
    let made = with_edits(device, &item, larger.map_or_else(small, |l| Ok(l.to_vec()))?)?;
    commonty_photos_render::fit(&made, 2 * size.pixels(), 2 * size.pixels())
}

// Hidden is kept out in one place, the library's queries; every id a
// request names must be one they show
fn checked(lib: &Photos, action: &Value, shown: bool) -> Result<Vec<[u8; 32]>, String> {
    if let Ok(i) = id(action) { lib.check(&[i], shown)?; }
    let ids: Vec<[u8; 32]> = action["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().and_then(commonty_photos_core::fingerprint::parse)).collect()).unwrap_or_default();
    if action["ids"].as_array().is_some_and(|a| a.len() != ids.len()) { return Err("not a photo's id".into()); }
    lib.check(&ids, shown)?;
    Ok(ids)
}

/// Reads the original kept under a name, from this device or a box.
pub type Fetch = Box<dyn Fn(&Device, &str) -> Result<Vec<u8>, String> + Send>;
fn fetch_original() -> Fetch { Box::new(|d, at| commonty_photos_store::library::read_original(&Store(d), at)) }

// the download of several originals under way, or the last one
#[cfg(not(target_os = "android"))]
#[derive(Clone, Default)]
struct Job { total: usize, done: usize, failed: Vec<String>, running: bool, stopped: bool }
#[cfg(not(target_os = "android"))]
#[derive(Default)]
struct Downloads(Arc<Mutex<Option<Arc<Mutex<Job>>>>>);
#[cfg(not(target_os = "android"))]
impl OfSitting for Downloads {
    const APP: &'static str = "photos";
}

// one photo at a time, the library held only to look each one up: a box
// that does not answer holds up nothing else. A file that fails is named and
// the rest go on
#[cfg(not(target_os = "android"))]
fn download(s: &Sitting, p: &Shared, ids: &[[u8; 32]], folder: &std::path::Path, fetch: Fetch, job: &Mutex<Job>) {
    let job = || job.lock().unwrap_or_else(|e| e.into_inner());
    for i in ids {
        if !s.now() || !job().running { break; }
        let found = {
            let lib = p.read();
            let shown = s.device().hidden_open();
            lib.get(i, shown).cloned().zip(lib.original_at(i, shown).ok())
        };
        let (name, saved) = match found {
            Some((item, at)) => {
                // with its edits, as one alone is (photos_download)
                let saved = whole_edit(s.device(), &item).and_then(|edits| {
                    let bytes = fetch(s.device(), &at)?;
                    let (name, bytes) = as_shown(s.device(), &item, edits, bytes)?;
                    // stopped or locked while it was fetched: not written
                    if !s.now() || !job().running { return Ok(()); }
                    save_new(folder, &name, &bytes)
                });
                (item.name, saved)
            }
            None => ("A photo no longer here".into(), Err("gone".into())),
        };
        let mut j = job();
        if !j.running { break; }
        j.done += 1;
        if let Err(e) = saved {
            eprintln!("photos: {name} not downloaded: {e}");
            j.failed.push(name);
        }
    }
    job().running = false;
}

// Windows takes these for devices, whatever follows the first dot
#[cfg(not(target_os = "android"))]
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let port = |p: &str| stem.strip_prefix(p).is_some_and(|n| matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "\u{b9}" | "\u{b2}" | "\u{b3}"));
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || port("COM") || port("LPT")
}

// A new file in `folder`, named as the photo is: only the last part of the
// name (it may come from another device or an import), numbered if taken
#[cfg(not(target_os = "android"))]
pub(crate) fn save_new(folder: &std::path::Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name.chars().filter(|c| !c.is_control() && !"<>:\"|?*".contains(*c)).take(180).collect();
    let name = name.trim_start_matches('.').trim_end_matches(['.', ' ']);
    let name = if name.is_empty() { "photo" } else { name };
    let name = if reserved(name) { format!("_{name}") } else { name.to_string() };
    let name = name.as_str();
    let (stem, ext) = match name.rfind('.') { Some(i) => name.split_at(i), None => (name, "") };
    for n in 1..10_000 {
        let file = if n == 1 { name.to_string() } else { format!("{stem} ({n}){ext}") };
        let path = folder.join(file);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => return f.write_all(bytes).and_then(|_| f.sync_all()).map_err(|e| {
                // half a photo is not left looking like one
                let _ = std::fs::remove_file(&path);
                format!("{name} not saved: {e}")
            }),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{name} not saved: {e}")),
        }
    }
    Err(format!("{name} not saved: too many files of that name"))
}

fn album_id(action: &Value) -> Result<String, String> {
    action["album"].as_str().filter(|a| a.len() == 32 && a.bytes().all(|c| c.is_ascii_hexdigit())).map(str::to_string).ok_or_else(|| "say which album".into())
}

// the chosen cover while it is in the album and shown, else the first photo
fn cover_of(lib: &Photos, album: &str, items: &[[u8; 32]]) -> Option<String> {
    let chosen = lib.library().details.get(album).and_then(|d| d.cover.as_ref());
    chosen.filter(|c| items.iter().any(|i| hex::encode(i) == **c)).cloned().or_else(|| items.first().map(hex::encode))
}

// an album as the list shows it; `items` are the ones shown
fn album_card(lib: &Photos, id: &str, name: &str, items: &[[u8; 32]], shown: bool) -> Value {
    let dates = || items.iter().filter_map(|i| lib.get(i, shown)).map(commonty_photos_core::dates::date);
    let (from, to) = (dates().min_by_key(|d| d.taken), dates().max_by_key(|d| d.taken));
    let cover = cover_of(lib, id, items);
    let edit = items.iter().find(|i| cover.as_deref() == Some(hex::encode(i).as_str())).and_then(|i| lib.library().get(i)).and_then(shown_as);
    json!({ "id": id, "name": name, "count": items.len(), "cover": cover, "edit": edit, "from": from.map(|d| d.taken), "to": to.map(|d| d.taken),
        "sure": from.zip(to).map(|(a, b)| [a.sure as u8, b.sure as u8]),
        "items": items.iter().map(hex::encode).collect::<Vec<_>>() })
}

// one album's page: its photos oldest first, or as the person put them
fn album_view(lib: &Photos, id: &str, shown: bool) -> Result<Value, String> {
    let a = lib.library().albums.get(id).ok_or("no such album")?;
    let d = lib.library().details.get(id).cloned().unwrap_or_default();
    let mut entries: Vec<index::Entry> = a.items.iter().filter_map(|i| lib.get(i, shown)).map(commonty_photos_core::library::entry).collect();
    if !d.by_hand { entries.sort_by(|a, b| a.taken.cmp(&b.taken).then(a.id.cmp(&b.id))); }
    let items: Vec<[u8; 32]> = entries.iter().map(|e| e.id).collect();
    let entries: Vec<Value> = entries.iter().map(|e| {
        let mut v = entry(lib, e);
        v["month"] = json!(e.month());
        v
    }).collect();
    Ok(json!({ "id": id, "name": a.name, "about": d.about, "cover": cover_of(lib, id, &items), "chosen": d.cover.is_some(), "manual": d.by_hand, "entries": entries }))
}

/// Part of a video for the `photo:` scheme: "/<token>/m/<id>" (or a shared
/// album's, "/<token>/a/<album>/m/<id>"), from
/// `start`, at most `len`: the bytes, where they start, the file's length.
pub use commonty_app_device::played::Played;



/// GStreamer's order for decoding videos on Linux (photos.md, Browsing):
/// the computer's hardware decoders first (VA-API, NVIDIA: the drivers'
/// licensed decoders), FFmpeg's software ones in gst-libav only when none
/// can. VA-API before NVIDIA's NVDEC, which starts slowly: each of its
/// decoders makes a CUDA context of its own (about 100 ms) and its plugin
/// probes every codec when it loads (1.7 s), so a laptop with both missed
/// HEVC's 300 ms. A computer with only NVIDIA still decodes on it, above
/// every decoder's own rank (PRIMARY + 1 at most).
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub const DECODER_RANKS: &str = "vah264dec:MAX,vah265dec:MAX,vaav1dec:MAX,vavp9dec:MAX,\
vaapih264dec:300,vaapih265dec:300,nvh264dec:290,nvh265dec:290,nvh264sldec:290,nvh265sldec:290,\
avdec_h264:MARGINAL,avdec_h265:MARGINAL";

/// Set before the window starts GStreamer; a person's own setting wins.
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub fn decoders_first() {
    if std::env::var_os("GST_PLUGIN_FEATURE_RANK").is_none() {
        std::env::set_var("GST_PLUGIN_FEATURE_RANK", DECODER_RANKS);
    }
}

/// The window's own page, as each system names its origin (Linux and Mac,
/// Windows and Android): only it may read a video's bytes with fetch.
pub fn app_origin(origin: &str) -> bool {
    matches!(origin, "tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost")
}

/// A Range header's first range: where it starts and how much it asks for.
pub fn range(header: Option<&str>) -> (u64, u64) {
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else { return (0, u64::MAX) };
    let first = spec.split(',').next().unwrap_or("").trim();
    match first.split_once('-') {
        Some((a, b)) if !a.is_empty() => {
            let start = a.trim().parse().unwrap_or(0);
            let len = b.trim().parse::<u64>().ok().map_or(u64::MAX, |end| end.saturating_sub(start).saturating_add(1));
            (start, len)
        }
        _ => (0, u64::MAX),
    }
}

/// "<w>x<h>", each 1 to the most a fitted picture may be.
pub fn fit_size(dims: &str) -> Option<(u32, u32)> {
    let (w, h) = dims.split_once('x')?;
    let ok = |s: &str| s.parse::<u32>().ok().filter(|n| (1..=commonty_photos_render::MOST_FIT).contains(n) && !s.starts_with('0'));
    Some((ok(w)?, ok(h)?))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[cfg(not(target_os = "android"))]
    #[test]
    fn a_saved_original_stays_in_the_folder_and_writes_over_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let into = tmp.path().join("in");
        std::fs::create_dir(&into).unwrap();
        for name in ["a.jpg", "a.jpg", "../../a.jpg", "..\\..\\b.jpg", "/etc/c.jpg", "..", ".hidden", "n:u\0l?.jpg",
            "con", "Com1.jpg", "lpt9.tar.gz", "aux .txt", "COM\u{b2}", "console.jpg", "com10.jpg"] {
            super::save_new(&into, name, name.as_bytes()).unwrap();
        }
        let names: std::collections::BTreeSet<String> = std::fs::read_dir(&into).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        let want = ["a.jpg", "a (2).jpg", "a (3).jpg", "b.jpg", "c.jpg", "photo", "hidden", "_nul.jpg",
            "_con", "_Com1.jpg", "_lpt9.tar.gz", "_aux .txt", "_COM\u{b2}", "console.jpg", "com10.jpg"];
        assert_eq!(names, want.iter().map(|n| n.to_string()).collect());
        assert_eq!(std::fs::read(into.join("a.jpg")).unwrap(), b"a.jpg", "the first is as it was");
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1, "nothing outside the folder");
    }
    use super::*;

    // GStreamer's reading of GST_PLUGIN_FEATURE_RANK: the last rank given for a name
    fn ranks(s: &str) -> std::collections::HashMap<&str, u32> {
        s.split(',').filter_map(|e| e.split_once(':')).map(|(name, r)| (name, match r {
            "NONE" => 0, "MARGINAL" => 64, "SECONDARY" => 128, "PRIMARY" => 256, "MAX" => i32::MAX as u32,
            n => n.parse().unwrap(),
        })).collect()
    }

    #[test]
    fn display_gpu_decodes_before_nvdec_and_software_last() {
        let r = ranks(DECODER_RANKS);
        for codec in ["h264", "h265"] {
            let [va, vaapi, nv, nvsl, sw] = [
                format!("va{codec}dec"), format!("vaapi{codec}dec"), format!("nv{codec}dec"),
                format!("nv{codec}sldec"), format!("avdec_{codec}"),
            ].map(|n| r[n.as_str()]);
            assert!(va > vaapi && vaapi > nv && nv == nvsl, "{codec}: {r:?}");
            // above every decoder's own rank (PRIMARY + 1); FFmpeg's MARGINAL
            assert!(nv > 257 && sw == 64, "{codec}: {r:?}");
        }
    }

    // as the phone's picker gives them: no path, a size or none, one that
    // only comes from its start on, one larger than what is held whole
    #[cfg(unix)]
    #[test]
    fn picked_photos_and_videos_of_any_size_are_added_with_their_dates() {
        use commonty_app_device::testing::{alone, PIN};
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(&tmp.path().join("app"));
        d.unlock(Some(PIN)).unwrap();
        let mut jpeg = Vec::new();
        image::RgbImage::from_pixel(64, 48, image::Rgb([90, 120, 30])).write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
        assert!(jpeg.len() > 500);
        // a video by its first bytes; its size is what counts here
        let mut film = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2".to_vec();
        film.extend((film.len()..commonty_photos_store::library::BIG as usize + 5_000).map(|n| (n % 253) as u8));
        let piped = |name: &str, bytes: &[u8], at: i64| {
            let bytes = std::sync::Arc::new(bytes.to_vec());
            Picked::new(name.into(), None, at, move || {
                let (r, mut w) = std::io::pipe()?;
                let bytes = bytes.clone();
                std::thread::spawn(move || std::io::Write::write_all(&mut w, &bytes));
                Ok(std::os::fd::OwnedFd::from(r).into())
            })
        };
        let at = |name: &str, bytes: &[u8]| { std::fs::write(tmp.path().join(name), bytes).unwrap(); Picked::at(tmp.path().join(name)) };
        let t = 1_560_000_000;
        let mut second = jpeg.clone();
        second.extend(b"another");
        let r = d.photos_add_picked(vec![piped("a.jpg", &jpeg, t), at("b.jpg", &second), piped("film.mp4", &film, t), at("film2.mp4", &film)]).unwrap();
        let ids: Vec<_> = r.as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap_or_else(|| panic!("{r}")).to_string()).collect();
        assert_eq!(ids.len(), 4);
        let p = photos(&d).unwrap();
        let lib = p.read();
        for (i, whole) in [(0, &jpeg), (1, &second), (2, &film), (3, &film)] {
            let id = id(&json!({ "id": ids[i] })).unwrap();
            assert!(lib.original(&Store(&d), &id, false).unwrap() == *whole, "{i}: not the same bytes");
        }
        // the date is the file's own where the picture says none
        for i in [0, 2] {
            assert_eq!(lib.get(&id(&json!({ "id": ids[i] })).unwrap(), false).unwrap().taken, t, "{i}");
        }
    }

    // one file is gone when it is read: the page hears its name and why, and
    // the one after it is still added (added.test.mjs has the words)
    #[cfg(all(unix, not(target_os = "android")))]
    #[test]
    fn a_picked_file_that_fails_is_named_and_the_next_is_added() {
        use commonty_app_device::testing::{alone, PIN};
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(&tmp.path().join("app"));
        d.unlock(Some(PIN)).unwrap();
        let mut jpeg = Vec::new();
        image::RgbImage::from_pixel(64, 48, image::Rgb([90, 120, 30])).write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
        std::fs::write(tmp.path().join("here.jpg"), jpeg).unwrap();
        let r = d.photos_add_picked(["gone.jpg", "here.jpg"].map(|n| Picked::at(tmp.path().join(n))).into()).unwrap();
        assert_eq!(r[0], json!({ "name": "gone.jpg", "error": "No such file or directory (os error 2)" }));
        assert!(r[1]["id"].is_string(), "{r}");
        // storage's own refusals begin with the name: said once
        assert_eq!(not_added("a.jpg", "a.jpg: busy"), json!({ "name": "a.jpg", "error": "busy" }));
    }
}

// What a sync holding the storage would have refused is kept by core's saves
#[cfg(all(test, unix))]
mod kept_when_busy {
    use super::*;
    use commonty_app_device::testing::{alone, hold_client, PIN};

    // another device's version of a file this one writes whole is never let
    // go unread, a sync under way or not
    #[cfg(unix)]
    #[test]
    fn a_copy_beside_a_file_stays_when_it_is_written() {
        crate::register();
        let (one, other) = (format!("photos/e/{}", "1".repeat(64)), format!("photos/e/{}", "2".repeat(64)));
        commonty_app_device::testing::a_copy_stays_beside_a_write("photos", &one, &other, &|d, n, b| Store(d).put(n, b), &|d, n| Store(d).get(n));
    }

    #[test]
    fn a_write_and_a_delete_are_kept_while_a_sync_holds_the_storage() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let s = Store(&d);
        let (changed, gone) = (format!("photos/h/{}", "c".repeat(64)), format!("photos/h/{}", "d".repeat(64)));
        let listed = || s.list("photos/h/").unwrap().into_iter().map(|l| l.0).collect::<Vec<_>>();
        s.put(&changed, b"one").unwrap();
        s.put(&gone, b"old").unwrap();
        assert_eq!(s.get(&changed).unwrap(), b"one");

        let sync = hold_client(&d);
        s.put(&changed, b"two").unwrap();
        s.delete(&gone).unwrap();
        assert_eq!(s.get(&changed).unwrap(), b"two", "read back at once");
        assert_eq!(s.get_range(&changed, 1, 9).unwrap(), b"wo", "a part of it too, to its end");
        assert!(s.get_range(&gone, 0, 1).is_err());
        assert!(s.get(&gone).is_err(), "deleted at once");
        assert_eq!(listed(), [changed.as_str()]);
        drop(sync);

        // given to storage before the next change there
        d.with_client_mut(|c| {
            assert_eq!(c.get(&changed).map_err(|e| e.to_string())?, b"two");
            assert!(c.heads_of(&gone).is_empty(), "the delete reached storage");
            Ok(())
        })
        .unwrap();
        assert_eq!(s.get(&changed).unwrap(), b"two");
        assert!(s.get(&gone).is_err());
        assert_eq!(listed(), [changed.as_str()]);
    }

    // Small files by core's saves, those `Store` uploads otherwise too: a
    // photo as it is when nothing of it is in storage yet
    struct AllKept<'a>(Store<'a>);
    impl Blobs for AllKept<'_> {
        fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.get(name) }
        fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.put(name, bytes) }
        fn delete(&self, name: &str) -> Result<(), String> { self.0.delete(name) }
        fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> { self.0.list(prefix) }
        fn age(&self) -> Option<i64> { self.0.age() }
    }

    // A photo saved while a sync holds the storage: a library that never saw
    // it shows its thumbnail and opens it, whole and by a part, before the
    // sync ends, and after
    #[test]
    fn a_photo_saved_while_a_sync_holds_the_storage_opens_at_once() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(&tmp.path().join("device"));
        d.unlock(Some(PIN)).unwrap();
        let s = Store(&d);
        let jpeg = |shade: u8| {
            let mut out = Vec::new();
            image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&image::RgbImage::from_pixel(640, 480, image::Rgb([shade, 90, 90]))).unwrap();
            out
        };
        let library = |dir: &str| Photos::open(&tmp.path().join(dir), [1; 32], [2; 32]).unwrap();

        let sync = hold_client(&d);
        let photo = jpeg(60);
        let added = library("one").add(&AllKept(Store(&d)), vec![Upload { name: "a.jpg".into(), bytes: photo.clone(), from: None, modified: 1_700_000_000, given: Default::default() }], 1_700_000_000).unwrap();
        let [Added::Entry { id, .. }] = added[..] else { panic!("not added") };
        let opens = |dir: &str| {
            let mut lib = library(dir);
            lib.refresh(&s).unwrap();
            assert_eq!(lib.unread(), 0, "{dir}");
            for size in [Size::Grid, Size::Grid2x, Size::Half, Size::Screen] {
                assert!(lib.image(&s, size, &id, true).unwrap().starts_with(&[0xff, 0xd8]), "{dir}: {}", size.name());
            }
            assert!(lib.original(&s, &id, true).unwrap() == photo, "{dir}");
            let name = lib.original_at(&id, true).unwrap();
            assert_eq!(s.get_range(&name, 3, 40).unwrap(), s.get(&name).unwrap()[3..43], "{dir}");
        };
        opens("while the sync holds it");
        drop(sync);
        opens("after it");
        d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        opens("in storage");
    }
}

#[cfg(all(test, unix, not(target_os = "android")))]
mod whose {
    use super::*;

    // a person may have a folder called photos: what is in it is no concern of
    // the app's, which reads, joins and frees what it lists
    #[test]
    fn an_app_lists_its_own_files_alone() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = commonty_app_device::testing::alone(tmp.path());
        d.unlock(Some("654321")).unwrap();
        let own = format!("photos/gone/{id}", id = "a".repeat(64));
        for n in [own.as_str(), "photos/gone/list", "photos/gone/a.txt", "photos/cat.jpg"] {
            d.save_file(n, b"1").unwrap();
        }
        let names: Vec<String> = Store(&d).list("photos/").unwrap().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, [own]);
    }

    // Files' names for them: said by the library, with the stored names as
    // they are, and never of a photo that is hidden or in Trash
    #[test]
    fn photos_are_named_for_files_and_nothing_stored_changes() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = commonty_app_device::testing::alone(tmp.path());
        d.unlock(Some("654321")).unwrap();
        let jpeg = |n: u8| {
            let mut out = Vec::new();
            image::RgbImage::from_pixel(64, 48, image::Rgb([n, 120, 30])).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).unwrap();
            out
        };
        // 2026-12-24 18:02:05 UTC
        let t = 1_798_135_325;
        let r = d.photos_add(vec![("lake.jpg".into(), jpeg(10), t), ("lake.jpg".into(), jpeg(90), t + 60), ("".into(), jpeg(170), t + 120), ("secret.jpg".into(), jpeg(210), t), ("gone.jpg".into(), jpeg(250), t)]).unwrap();
        let ids: Vec<Value> = r.as_array().unwrap().iter().map(|a| a["id"].clone()).collect();
        d.photos(&json!({ "do": "hide", "id": ids[3], "on": true })).unwrap();
        d.photos(&json!({ "do": "trash", "id": ids[4] })).unwrap();
        d.photos_open_hidden(&Some(zeroize::Zeroizing::new("654321".into()))).unwrap();
        let stored = || Store(&d).list("photos/").unwrap();
        let before = stored();
        let mut named: Vec<(String, Value)> = d.photos(&json!({ "do": "named" })).unwrap().as_array().unwrap().iter().map(|p| (p["name"].as_str().unwrap().into(), p["id"].clone())).collect();
        named.sort_by(|a, b| a.0.cmp(&b.0));
        let want = [("2026-12-24 18.04.05.jpg", 2), ("lake (2).jpg", 1), ("lake.jpg", 0)].map(|(n, i)| (format!("Photos/2026/12 December/{n}"), ids[i].clone()));
        assert_eq!(named, want);
        assert_eq!(stored(), before);
        d.lock(commonty_app_core::lock::Why::Asked);
        assert!(d.photos(&json!({ "do": "named" })).is_err());
    }
}
