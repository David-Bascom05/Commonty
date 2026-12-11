//! Photos in the app (docs/design/photos.md): the library over the account's
//! personal storage (commonty-photos-store), the `photos` command for the
//! window, and the `photo:` scheme the window's <img> and <video> read
//! pictures from, served from memory or this device's sealed disk copy so
//! scrolling never waits on the network. The page never holds a key; it only
//! names a picture by its entry's random id.
use crate::device::Device;
use commonty_photos_core::{index, library::View, pack::Size};
use commonty_photos_store::{library::Upload, Blobs, Photos};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use crate::photos_fit::Fitted;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

// the hidden folder stays open this long after the device's own check, and
// closes when the device locks
const HIDDEN_OPEN: u64 = 300;
fn hidden_until() -> &'static Mutex<HashMap<PathBuf, u64>> {
    static H: OnceLock<Mutex<HashMap<PathBuf, u64>>> = OnceLock::new();
    H.get_or_init(Default::default)
}

// the open library per device directory, dropped when the device locks
// with the token picture addresses carry: new each time the library opens,
// so a lock makes every address the window's cache holds useless; and the
// pictures fitted to the viewer (photos_fit.rs), gone with it. Pictures and
// queries read the library together; only changes wait for each other
#[derive(Clone)]
struct Opened {
    lib: Arc<RwLock<Photos>>,
    token: String,
    fitted: Arc<Fitted>,
}
// fitted pictures this device keeps in memory
const MOST_FITTED: usize = 192 << 20;
fn open() -> &'static Mutex<HashMap<PathBuf, Opened>> {
    static OPEN: OnceLock<Mutex<HashMap<PathBuf, Opened>>> = OnceLock::new();
    OPEN.get_or_init(Default::default)
}

// What opening Photos needs, made ready at an unlock so it never waits for
// the client: this device's Photos cache key (unsealed off the unlock: a
// TPM's unsealing is slow) and the account's fingerprint key, for that
// sitting alone (its lock epoch). Wiped at every lock; never the device key
struct Kept {
    epoch: u64,
    key: zeroize::Zeroizing<[u8; 32]>,
    fp: zeroize::Zeroizing<[u8; 32]>,
}
// the kept keys by device directory, and a count each lock moves on, so an
// unsealing that finishes after a lock keeps nothing
fn kept() -> &'static Mutex<(HashMap<PathBuf, Kept>, u64)> {
    static K: OnceLock<Mutex<(HashMap<PathBuf, Kept>, u64)>> = OnceLock::new();
    K.get_or_init(Default::default)
}
// one opening (or key made) at a time, so one key is made and one library opened
static OPENING: Mutex<()> = Mutex::new(());

// this device's Photos cache key, sealed to its device key: made the first time
fn cache_key(dir: &std::path::Path, device_key: &dyn commonty_storage::keys::DeviceKey) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let sealed = dir.join("key.sealed");
    Ok(zeroize::Zeroizing::new(match std::fs::read(&sealed) {
        Ok(b) => {
            let open = zeroize::Zeroizing::new(device_key.unseal(&b).map_err(|e| e.to_string())?);
            open.as_slice().try_into().map_err(|_| "a damaged photos key")?
        }
        Err(_) => {
            let k: [u8; 32] = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
            let s = commonty_storage::keys::seal_to(&device_key.seal_public(), &k).map_err(|e| e.to_string())?;
            commonty_storage::boxes::atomic_write(dir, "key.sealed", &s, None).map_err(|e| e.to_string())?;
            k
        }
    }))
}

/// At an unlock, for the sitting `epoch`: Photos' keys made ready on a
/// thread of their own, for a person who has used Photos here.
pub(crate) fn keep_keys(dir: &std::path::Path, c: &commonty_storage::client::Client, epoch: u64) {
    let photos = dir.join("photos");
    if !photos.join("key.sealed").exists() { return; }
    let Ok(gen0) = c.ring().gen(0) else { return };
    let fp = zeroize::Zeroizing::new(commonty_photos_core::fingerprint::key(&gen0.data));
    let device_key = c.device_key();
    let at = kept().lock().unwrap_or_else(|e| e.into_inner()).1;
    let dir = dir.to_path_buf();
    std::thread::spawn(move || {
        let key = {
            let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
            cache_key(&photos, device_key.as_ref())
        };
        drop(device_key);
        let Ok(key) = key else { return };
        let mut k = kept().lock().unwrap_or_else(|e| e.into_inner());
        if k.1 == at { k.0.insert(dir, Kept { epoch, key, fp }); }
    });
}

/// The device locked, by any way: the kept keys go.
pub(crate) fn forget_keys(dir: &std::path::Path) {
    let mut k = kept().lock().unwrap_or_else(|e| e.into_inner());
    k.0.remove(dir);
    k.1 += 1;
}

// for the end-to-end tests (e2e.rs)
#[cfg(all(test, unix))]
pub(crate) fn keys_kept(dir: &std::path::Path) -> bool {
    kept().lock().unwrap_or_else(|e| e.into_inner()).0.contains_key(dir)
}

/// The library closed as at a restart, its keys kept as an unlock keeps them.
#[cfg(all(test, unix))]
pub(crate) fn close_library(device: &Device) {
    open().lock().unwrap_or_else(|e| e.into_inner()).remove(&device.dir);
}

/// Forget the open library (the device locked).
pub(crate) fn forget(device: &Device) {
    forget_keys(&device.dir);
    crate::photos_albums::forget();
    crate::photos_agent::forget();
    open().lock().unwrap_or_else(|e| e.into_inner()).remove(&device.dir);
    hidden_until().lock().unwrap_or_else(|e| e.into_inner()).remove(&device.dir);
    crate::map::forget(device);
}

pub(crate) struct Store<'a>(pub(crate) &'a Device);
impl Blobs for Store<'_> {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.with_client(|c| c.get(name).map_err(|e| e.to_string())) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.with_client_mut(|c| c.put(name, bytes).map(|_| ()).map_err(|e| e.to_string())) }
    fn delete(&self, name: &str) -> Result<(), String> { self.0.with_client_mut(|c| c.delete(name).map_err(|e| e.to_string())) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        self.0.with_client(|c| Ok(c.list().into_iter().filter(|l| l.name.starts_with(prefix))
            .map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect()))
    }
    fn put_reader(&self, name: &str, r: &mut dyn std::io::Read) -> Result<(), String> {
        self.0.with_client_mut(|c| c.put_reader(name, r).map(|_| ()).map_err(|e| e.to_string()))
    }

    fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        use std::io::{Read, Seek, SeekFrom};
        self.0.with_client(|c| {
            let mut r = c.reader(name).map_err(|e| e.to_string())?;
            r.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            r.take(len).read_to_end(&mut out).map_err(|e| e.to_string())?;
            Ok(out)
        })
    }
    fn age(&self) -> Option<i64> {
        let synced = self.0.inner().synced;
        (synced > 0).then(|| crate::device::now().saturating_sub(synced) as i64)
    }
}

fn photos(device: &Device) -> Result<Arc<RwLock<Photos>>, String> { opened(device).map(|o| o.lib) }
/// This opening's token: what the window's picture addresses carry.
pub(crate) fn session_token(device: &Device) -> Result<String, String> { opened(device).map(|o| o.token) }
pub(crate) fn library_of(device: &Device) -> Result<Arc<RwLock<Photos>>, String> { photos(device) }
/// Whether the person has used Photos on this device (its key is here).
pub(crate) fn used_here(device: &Device) -> bool { device.dir.join("photos").join("key.sealed").exists() }

fn opened(device: &Device) -> Result<Opened, String> {
    if let Some(p) = open().lock().unwrap_or_else(|e| e.into_inner()).get(&device.dir) { return Ok(p.clone()); }
    let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = open().lock().unwrap_or_else(|e| e.into_inner()).get(&device.dir) { return Ok(p.clone()); }
    let dir = device.dir.join("photos");
    // the keys kept from this sitting's unlock: a sync holding the client
    // never holds Photos up. Else the client's, for the device key (the file
    // and the unsealing, a TPM's on some devices, wait outside the device's
    // state, which the status reads: 2026-12-10, 237 ms behind an unlock)
    let epoch = device.session().ok_or("locked")?;
    let ready = kept().lock().unwrap_or_else(|e| e.into_inner()).0.get(&device.dir)
        .filter(|k| k.epoch == epoch).map(|k| (k.key.clone(), k.fp.clone()));
    let (key, fp_key) = match ready {
        Some(k) => k,
        None => {
            let (device_key, fp) = device.with_client(|c| {
                let gen0 = c.ring().gen(0).map_err(|e| e.to_string())?;
                Ok((c.device_key(), zeroize::Zeroizing::new(commonty_photos_core::fingerprint::key(&gen0.data))))
            })?;
            (cache_key(&dir, device_key.as_ref())?, fp)
        }
    };
    let (key, fp_key) = (*key, *fp_key);
    let p = Arc::new(RwLock::new(Photos::open(&dir.join("cache"), key, fp_key)?));
    let token = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    let weak = Arc::downgrade(&p);
    let fitted = Fitted::new(MOST_FITTED, Box::new(move |id, size| {
        let lib = weak.upgrade()?;
        let i = commonty_photos_core::fingerprint::parse(id)?;
        let read = lib.read().unwrap_or_else(|e| e.into_inner());
        read.screen_local(&i, size)
    }));
    let o = Opened { lib: p, token, fitted };
    open().lock().unwrap_or_else(|e| e.into_inner()).insert(device.dir.clone(), o.clone());
    Ok(o)
}

fn view(v: &Value) -> Result<View, String> {
    Ok(match v["view"].as_str().unwrap_or("timeline") {
        "timeline" => View::Timeline, "favourites" => View::Favourites, "hidden" => View::Hidden, "trash" => View::Trash,
        _ => return Err("no such view".into()),
    })
}
fn id(v: &Value) -> Result<[u8; 32], String> {
    commonty_photos_core::fingerprint::parse(v["id"].as_str().ok_or("say which photo")?).ok_or_else(|| "not a photo's id".into())
}
fn entry(e: &index::Entry) -> Value {
    json!({ "id": hex::encode(e.id), "taken": e.taken, "offset": e.offset_minutes, "w": e.width, "h": e.height,
        "media": e.media as u8, "flags": e.flags, "duration": e.duration_ms })
}

impl Device {
    /// Every Photos call first: refused while the device is locked.
    /// Never waits on a client out on the network (a sync): Photos reads
    /// from this device's copies, and a change waits for the client itself
    pub(crate) fn photos_unlocked(&self) -> Result<(), String> { self.unlocked_here() }

    fn hidden_open(&self) -> bool {
        hidden_until().lock().unwrap_or_else(|e| e.into_inner()).get(&self.dir).is_some_and(|t| crate::device::now() < *t)
    }

    /// The device's own check (its PIN, the phone's fingerprint or face),
    /// then the hidden folder is open for HIDDEN_OPEN.
    pub(crate) fn photos_open_hidden(&self, pin: &Option<zeroize::Zeroizing<String>>) -> Result<Value, String> {
        self.photos_unlocked()?;
        self.ask_again(pin)?;
        hidden_until().lock().unwrap_or_else(|e| e.into_inner()).insert(self.dir.clone(), crate::device::now() + HIDDEN_OPEN);
        Ok(json!({ "ok": true, "for": HIDDEN_OPEN }))
    }

    /// Hidden locked again (the person left it): its next opening asks again.
    pub(crate) fn photos_close_hidden(&self) -> Result<Value, String> {
        hidden_until().lock().unwrap_or_else(|e| e.into_inner()).remove(&self.dir);
        Ok(json!({ "ok": true }))
    }

    /// The freeing pass, when a week has gone by since it last ran here
    /// (`Photos::weekly`, its safety rules there): after an unlock has taken
    /// storage's state, only for a person who has used Photos on this device.
    pub(crate) fn photos_weekly(&self) {
        if self.photos_unlocked().is_err() || !self.dir.join("photos").join("key.sealed").exists() { return; }
        let Ok(p) = photos(self) else { return };
        let mut lib = p.write().unwrap_or_else(|e| e.into_inner());
        match lib.weekly(&Store(self), crate::device::now() as i64) {
            Ok(Some(f)) => eprintln!("photos: weekly pass, {} left Trash, {} originals freed", f.left_trash, f.originals),
            Ok(None) => {}
            Err(e) => eprintln!("photos: weekly pass not run: {e}"),
        }
    }

    /// Uploads made by an import, added to the library.
    pub(crate) fn photos_add_uploads(&self, ups: Vec<Upload>) -> Result<Vec<commonty_photos_store::Added>, String> {
        self.photos_unlocked()?;
        let p = photos(self)?;
        let mut lib = p.write().unwrap_or_else(|e| e.into_inner());
        lib.add(&Store(self), ups, crate::device::now() as i64)
    }

    /// A file too large to hold whole, streamed in (`Photos::add_big`).
    pub(crate) fn photos_add_big(&self, open: &dyn Fn() -> std::io::Result<Box<dyn std::io::Read>>, up: Upload) -> Result<commonty_photos_store::Added, String> {
        self.photos_unlocked()?;
        let p = photos(self)?;
        let mut lib = p.write().unwrap_or_else(|e| e.into_inner());
        lib.add_big(&Store(self), open, up, crate::device::now() as i64)
    }

    /// Entries put in the album of this name, made if there is none.
    pub(crate) fn photos_album_named_add(&self, name: &str, ids: &[[u8; 32]]) -> Result<(), String> {
        self.photos_unlocked()?;
        let p = photos(self)?;
        let mut lib = p.write().unwrap_or_else(|e| e.into_inner());
        let b = Store(self);
        let album = lib.album_named(&b, name, crate::device::now() as i64)?;
        lib.album(&b, &album, |l| l.album_add(&album, ids))
    }

    /// A photo's original, byte for byte, and its name: what Download saves.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn photos_original(&self, action: &Value) -> Result<(String, Vec<u8>), String> {
        self.photos_unlocked()?;
        let p = photos(self)?;
        let lib = p.read().unwrap_or_else(|e| e.into_inner());
        let shown = self.hidden_open();
        let i = id(action)?;
        let name = lib.get(&i, shown).ok_or("no such photo")?.name.clone();
        Ok((name, lib.original(&Store(self), &i, shown)?))
    }

    /// Files the person picked, added to the library.
    pub(crate) fn photos_add(&self, files: Vec<(String, Vec<u8>, i64)>) -> Result<Value, String> {
        self.photos_unlocked()?;
        let p = photos(self)?;
        let mut lib = p.write().unwrap_or_else(|e| e.into_inner());
        let ups = files.into_iter().map(|(name, bytes, modified)| Upload { name, bytes, from: Some("added".into()), modified, given: Default::default() }).collect();
        let added = lib.add(&Store(self), ups, crate::device::now() as i64)?;
        Ok(json!(added.iter().map(|a| match a {
            commonty_photos_store::Added::Entry { id, shared } => json!({ "id": hex::encode(id), "shared": shared }),
            commonty_photos_store::Added::Failed(e) => json!({ "error": e }),
        }).collect::<Vec<_>>()))
    }

    /// The window's Photos requests. Hidden photos ask the device's own
    /// check first (photos.md, Browsing), as the window cannot.
    pub fn photos(&self, action: &Value) -> Result<Value, String> {
        self.photos_unlocked()?;
        let p = photos(self)?;
        let b = Store(self);
        let what = action["do"].as_str().ok_or("say what to do")?;
        if what.starts_with("shared") {
            drop(p);
            return self.photos_shared(action);
        }
        if what == "refresh" {
            let mut lib = p.write().unwrap_or_else(|e| e.into_inner());
            lib.refresh(&b)?;
            return Ok(json!({ "ok": true }));
        }
        let shown = self.hidden_open();
        if what == "ahead" {
            // the photos on screen and near it, to fit to the viewer first
            let ids: Vec<String> = action["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str())
                .filter(|x| commonty_photos_core::fingerprint::parse(x).is_some()).map(str::to_string).take(200).collect()).unwrap_or_default();
            let size = action["fit"].as_str().and_then(fit_size);
            opened(self)?.fitted.ahead(&ids, size);
            return Ok(json!({ "ok": true }));
        }
        if matches!(what, "open" | "session" | "summary" | "month" | "details" | "albums" | "places") {
            let lib = p.read().unwrap_or_else(|e| e.into_inner());
            checked(&lib, action, shown)?;
            return match what {
                "session" => Ok(json!({ "token": opened(self)?.token })),
                // the timeline's first screen in one call: token, months and
                // the newest month's photos
                "open" => {
                    let v = view(action)?;
                    let months = lib.summary(v, shown);
                    let first = months.first().map(|m| {
                        let size = if action["dpr"].as_f64().unwrap_or(1.0) > 1.5 { Size::Grid2x } else { Size::Grid };
                        lib.prefetch(&b, size, m.month);
                        json!({ "month": m.month, "entries": lib.month(v, m.month, shown).iter().map(entry).collect::<Vec<_>>() })
                    });
                    Ok(json!({ "token": opened(self)?.token,
                        "summary": months.iter().map(|m| json!({ "month": m.month, "count": m.count })).collect::<Vec<_>>(), "first": first }))
                }
                "summary" => Ok(json!(lib.summary(view(action)?, shown).iter().map(|m| json!({ "month": m.month, "count": m.count })).collect::<Vec<_>>())),
                "month" => {
                    let month = action["month"].as_u64().and_then(|m| u32::try_from(m).ok()).ok_or("say which month")?;
                    let v = view(action)?;
                    let size = if action["dpr"].as_f64().unwrap_or(1.0) > 1.5 { Size::Grid2x } else { Size::Grid };
                    lib.prefetch(&b, size, month);
                    Ok(json!(lib.month(v, month, shown).iter().map(entry).collect::<Vec<_>>()))
                }
                "details" => Ok(json!(lib.get(&id(action)?, shown).ok_or("no such photo")?)),
                // [id, lat, lon, taken] each, for the map's clusters
                "places" => Ok(json!(lib.places().iter().map(|(i, lat, lon, t)| json!([hex::encode(i), lat, lon, t])).collect::<Vec<_>>())),
                _ => Ok(json!(lib.albums_shown(shown).iter().map(|(k, name, items)| json!({ "id": k, "name": name, "count": items.len(),
                    "cover": items.first().map(hex::encode), "items": items.iter().map(hex::encode).collect::<Vec<_>>() })).collect::<Vec<_>>())),
            };
        }
        let mut lib = p.write().unwrap_or_else(|e| e.into_inner());
        let ids = checked(&lib, action, shown)?;
        match what {
            "favourite" | "hide" | "trash" | "restore" | "caption" => {
                let i = id(action)?;
                let on = action["on"].as_bool().unwrap_or(true);
                let now = crate::device::now() as i64;
                let caption = action["text"].as_str().map(str::to_string);
                lib.change(&b, &i, now, |l| match what {
                    "favourite" => l.favourite(&i, on),
                    "hide" => l.hide(&i, on),
                    "trash" => l.trash(&i, now),
                    "restore" => l.restore(&i),
                    _ => l.caption(&i, caption),
                })?;
                Ok(json!({ "ok": true }))
            }
            "edit" => {
                let i = id(action)?;
                let recipe = if action["recipe"].is_null() { None } else { Some(serde_json::from_value(action["recipe"].clone()).map_err(|e| e.to_string())?) };
                lib.change(&b, &i, crate::device::now() as i64, |l| l.edit(&i, recipe))?;
                Ok(json!({ "ok": true }))
            }
            "trashDays" => {
                let days = action["days"].as_u64().and_then(|d| u32::try_from(d).ok()).ok_or("say how many days")?;
                lib.set_trash_days(&b, days)?;
                Ok(json!({ "ok": true }))
            }
            "emptyTrash" => Ok(json!({ "gone": lib.purge(&b, crate::device::now() as i64, true, shown)? })),
            "albumNew" | "albumAdd" | "albumRemove" | "albumDelete" => {
                let album = action["album"].as_str().filter(|a| a.len() == 32 && a.bytes().all(|c| c.is_ascii_hexdigit())).ok_or("say which album")?.to_string();
                let entries = ids.clone();
                let name = action["name"].as_str().unwrap_or("").to_string();
                let now = crate::device::now() as i64;
                lib.album(&b, &album, |l| match what {
                    "albumNew" => l.album_new(&album, &name, now),
                    "albumAdd" => l.album_add(&album, &entries),
                    "albumRemove" => l.album_remove(&album, &entries),
                    _ => { l.albums.remove(&album); Ok(()) }
                })?;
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
    pub(crate) fn photo_bytes(&self, path: &str) -> Result<(Vec<u8>, &'static str, bool), String> {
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
        if kind == "f" { return Ok((crate::map::glyph(self, rest)?, "application/x-protobuf", true)); }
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
        let i = commonty_photos_core::fingerprint::parse(id).ok_or("no such picture")?;
        let shown = self.hidden_open();
        let keep = {
            let lib = o.lib.read().unwrap_or_else(|e| e.into_inner());
            lib.check(&[i], shown)?;
            lib.cacheable(&i)
        };
        let screen = |size| o.lib.read().unwrap_or_else(|e| e.into_inner()).image(&Store(self), size, &i, shown);
        match fitted {
            // a hidden photo's fitted picture is made each time, never kept
            Some(fit) if keep => Ok((o.fitted.get(id, fit, screen)?.to_vec(), "image/jpeg", keep)),
            Some(fit) => Ok((commonty_photos_render::fit(&screen(crate::photos_fit::from_size(fit))?, fit.0, fit.1)?, "image/jpeg", keep)),
            None => Ok((screen(size)?, "image/jpeg", keep)),
        }
    }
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

/// Part of a video for the `photo:` scheme: "/<token>/m/<id>" (or a shared
/// album's, "/<token>/a/<album>/m/<id>"), from
/// `start`, at most `len`: the bytes, where they start, the file's length,
/// and whether the window may keep them.
pub(crate) struct Played { pub bytes: Vec<u8>, pub start: u64, pub total: u64, pub keep: bool }

impl Device {
    /// The opening seconds of the videos among these photos, kept on this
    /// device ahead of their opening (the window's "ahead"; slow, so the
    /// command calls it off the window's call).
    pub(crate) fn photos_warm_videos(&self, action: &Value) {
        let Ok(o) = opened(self) else { return };
        let ids: Vec<[u8; 32]> = action["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().and_then(commonty_photos_core::fingerprint::parse)).take(200).collect()).unwrap_or_default();
        for i in ids {
            if self.photos_unlocked().is_err() { return; }
            let lib = o.lib.read().unwrap_or_else(|e| e.into_inner());
            if lib.get(&i, false).is_some_and(|e| e.media == 1) { let _ = lib.video_head(&Store(self), &i, false); }
        }
    }

    pub(crate) fn video_bytes(&self, path: &str, start: u64, len: u64) -> Result<Played, String> {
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
        let lib = o.lib.read().unwrap_or_else(|e| e.into_inner());
        let (bytes, total) = lib.video_range(&Store(self), &i, shown, start, len)?;
        if bytes.is_empty() { return Err("nothing there".into()); }
        Ok(Played { bytes, start, total, keep: lib.cacheable(&i) })
    }
}

/// GStreamer's order for decoding videos on Linux (photos.md, Browsing):
/// the computer's hardware decoders first (VA-API, NVIDIA: the drivers'
/// licensed decoders), FFmpeg's software ones in gst-libav only when none
/// can. Set before the window starts GStreamer; a person's own setting wins.
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub(crate) const DECODER_RANKS: &str = "vah264dec:MAX,vah265dec:MAX,vaav1dec:MAX,vavp9dec:MAX,\
vaapih264dec:MAX,vaapih265dec:MAX,nvh264dec:MAX,nvh265dec:MAX,nvh264sldec:MAX,nvh265sldec:MAX,\
avdec_h264:MARGINAL,avdec_h265:MARGINAL";

#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub(crate) fn decoders_first() {
    if std::env::var_os("GST_PLUGIN_FEATURE_RANK").is_none() {
        std::env::set_var("GST_PLUGIN_FEATURE_RANK", DECODER_RANKS);
    }
}

/// The window's own page, as each system names its origin (Linux and Mac,
/// Windows and Android): only it may read a video's bytes with fetch.
pub(crate) fn app_origin(origin: &str) -> bool {
    matches!(origin, "tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost")
}

/// A Range header's first range: where it starts and how much it asks for.
pub(crate) fn range(header: Option<&str>) -> (u64, u64) {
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
pub(crate) fn fit_size(dims: &str) -> Option<(u32, u32)> {
    let (w, h) = dims.split_once('x')?;
    let ok = |s: &str| s.parse::<u32>().ok().filter(|n| (1..=commonty_photos_render::MOST_FIT).contains(n) && !s.starts_with('0'));
    Some((ok(w)?, ok(h)?))
}
