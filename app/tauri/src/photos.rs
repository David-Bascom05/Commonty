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
use std::sync::{Arc, Mutex, OnceLock};

// the open library per device directory, dropped when the device locks
fn open() -> &'static Mutex<HashMap<PathBuf, Arc<Mutex<Photos>>>> {
    static OPEN: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<Photos>>>>> = OnceLock::new();
    OPEN.get_or_init(Default::default)
}

/// Forget the open library (the device locked).
pub(crate) fn forget(device: &Device) {
    open().lock().unwrap_or_else(|e| e.into_inner()).remove(&device.dir);
}

struct Store<'a>(&'a Device);
impl Blobs for Store<'_> {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.with_client(|c| c.get(name).map_err(|e| e.to_string())) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.with_client_mut(|c| c.put(name, bytes).map(|_| ()).map_err(|e| e.to_string())) }
    fn delete(&self, name: &str) -> Result<(), String> { self.0.with_client_mut(|c| c.delete(name).map_err(|e| e.to_string())) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        self.0.with_client(|c| Ok(c.list().into_iter().filter(|l| l.name.starts_with(prefix))
            .map(|l| (l.name, format!("{}.{}", l.version.device, l.version.seq))).collect()))
    }
    fn age(&self) -> Option<i64> {
        let synced = self.0.inner().synced;
        (synced > 0).then(|| crate::device::now().saturating_sub(synced) as i64)
    }
}

fn photos(device: &Device) -> Result<Arc<Mutex<Photos>>, String> {
    if let Some(p) = open().lock().unwrap_or_else(|e| e.into_inner()).get(&device.dir) { return Ok(p.clone()); }
    let dir = device.dir.join("photos");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // this device's cache key, sealed to its device key; the account's
    // fingerprint key, the same on every device of the account
    let (key, fp_key) = device.with_client(|c| {
        let device_key = c.device_key();
        let sealed = dir.join("key.sealed");
        let key: [u8; 32] = match std::fs::read(&sealed) {
            Ok(b) => device_key.unseal(&b).map_err(|e| e.to_string())?.try_into().map_err(|_| "a damaged photos key")?,
            Err(_) => {
                let k: [u8; 32] = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
                let s = commonty_storage::keys::seal_to(&device_key.seal_public(), &k).map_err(|e| e.to_string())?;
                commonty_storage::boxes::atomic_write(&dir, "key.sealed", &s, None).map_err(|e| e.to_string())?;
                k
            }
        };
        let gen0 = c.ring().gen(0).map_err(|e| e.to_string())?;
        Ok((key, commonty_photos_core::fingerprint::key(&gen0.data)))
    })?;
    let p = Arc::new(Mutex::new(Photos::open(&dir.join("cache"), key, fp_key)?));
    open().lock().unwrap_or_else(|e| e.into_inner()).insert(device.dir.clone(), p.clone());
    Ok(p)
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
    /// The window's Photos requests. Hidden photos ask the device's own
    /// check first (photos.md, Browsing), as the window cannot.
    pub fn photos(&self, action: &Value) -> Result<Value, String> {
        let p = photos(self)?;
        let b = Store(self);
        let what = action["do"].as_str().ok_or("say what to do")?;
        if what == "refresh" {
            let mut lib = p.lock().unwrap_or_else(|e| e.into_inner());
            lib.refresh(&b)?;
            return Ok(json!({ "ok": true }));
        }
        let mut lib = p.lock().unwrap_or_else(|e| e.into_inner());
        match what {
            "summary" => Ok(json!(lib.summary(view(action)?).iter().map(|m| json!({ "month": m.month, "count": m.count })).collect::<Vec<_>>())),
            "month" => {
                let month = action["month"].as_u64().and_then(|m| u32::try_from(m).ok()).ok_or("say which month")?;
                let v = view(action)?;
                let size = if action["dpr"].as_f64().unwrap_or(1.0) > 1.5 { Size::Grid2x } else { Size::Grid };
                lib.prefetch(&b, size, month);
                Ok(json!(lib.month(v, month).iter().map(entry).collect::<Vec<_>>()))
            }
            "details" => Ok(json!(lib.library().get(&id(action)?).ok_or("no such photo")?)),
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
            "emptyTrash" => Ok(json!({ "gone": lib.purge(&b, crate::device::now() as i64, true)? })),
            "albumNew" | "albumAdd" | "albumRemove" | "albumDelete" => {
                let album = action["album"].as_str().filter(|a| a.len() == 32 && a.bytes().all(|c| c.is_ascii_hexdigit())).ok_or("say which album")?.to_string();
                let entries: Vec<[u8; 32]> = action["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().and_then(commonty_photos_core::fingerprint::parse)).collect()).unwrap_or_default();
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
            "albums" => Ok(json!(lib.library().albums.iter().map(|(k, a)| json!({ "id": k, "name": a.name, "count": a.items.len(),
                "cover": a.items.first().map(hex::encode), "items": a.items.iter().map(hex::encode).collect::<Vec<_>>() })).collect::<Vec<_>>())),
            "add" => {
                // files the person chose in the system's dialog or dropped
                let paths: Vec<PathBuf> = action["paths"].as_array().ok_or("say which files")?.iter()
                    .filter_map(|p| p.as_str().map(PathBuf::from)).collect();
                let mut ups = Vec::new();
                for path in paths {
                    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
                    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    ups.push(Upload { name, bytes, from: Some("added".into()), modified });
                }
                let added = lib.add(&b, ups, crate::device::now() as i64)?;
                Ok(json!(added.iter().map(|a| match a {
                    commonty_photos_store::Added::Entry { id, shared } => json!({ "id": hex::encode(id), "shared": shared }),
                    commonty_photos_store::Added::Failed(e) => json!({ "error": e }),
                }).collect::<Vec<_>>()))
            }
            _ => Err("not a Photos request".into()),
        }
    }

    /// A picture for the `photo:` scheme: "/g/<id>", "/g2/<id>" or "/s/<id>".
    pub(crate) fn photo_bytes(&self, path: &str) -> Result<Vec<u8>, String> {
        let mut parts = path.trim_start_matches('/').splitn(2, '/');
        let size = match parts.next() { Some("g") => Size::Grid, Some("g2") => Size::Grid2x, Some("s") => Size::Screen, _ => return Err("no such picture".into()) };
        let i = commonty_photos_core::fingerprint::parse(parts.next().unwrap_or_default()).ok_or("no such picture")?;
        let p = photos(self)?;
        let lib = p.lock().unwrap_or_else(|e| e.into_inner());
        lib.image(&Store(self), size, &i)
    }
}
