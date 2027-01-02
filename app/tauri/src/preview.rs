//! `--preview`: the app on a made-up account with made-up photos, for the
//! owner to click through work that is not merged yet. In a build with the
//! feature `preview` alone, which no release has (.github/tests/test_preview.py).
//!
//! Everything it keeps is in COMMONTY_PREVIEW_HOME, a folder of its own, and
//! every address it has is a port nothing listens on, or its own two people's
//! service and boxes on this computer (preview_family.rs). What it shows is read from `world` in
//! that folder (tests/photos/preview/world.py makes it), once.
#[allow(unused_imports)]
use crate::services::prelude::*;
use commonty_app_device::device::Device;
use commonty_photos_store::library::{Given, Upload};
use commonty_photos_store::Added;
use crate::photos::Bring;
use serde_json::{json, Value};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tauri::Manager;

pub const FLAG: &str = "--preview";
/// What the app asks for when it locked itself
const PIN: &str = "123456";
const NOWHERE: &str = "http://127.0.0.1:9";
// so many are added at a time, with what is there already on the screen
const AT_ONCE: usize = 24;

pub fn on() -> bool { std::env::args().any(|a| a == FLAG) }

fn fail(what: impl std::fmt::Display) -> ! {
    eprintln!("{FLAG}: {what}");
    std::process::exit(2);
}

// The folder everything is kept in: one that is there, and neither holds nor
// is in what the person's own app keeps
fn root(home: Option<OsString>, person: Option<OsString>, data: Option<OsString>) -> Result<PathBuf, String> {
    let root = PathBuf::from(home.ok_or("set COMMONTY_PREVIEW_HOME to a folder of the preview's own")?);
    if !root.is_absolute() || !root.is_dir() { return Err(format!("COMMONTY_PREVIEW_HOME {} is not an absolute folder that exists", root.display())); }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let person = person.map(PathBuf::from).and_then(|p| p.canonicalize().ok());
    let own = data.map(PathBuf::from).or_else(|| person.as_ref().map(|h| h.join(".local/share"))).map(|d| d.join("org.commonty.app"));
    let own = own.map(|d| d.canonicalize().unwrap_or(d));
    if person.is_some_and(|p| p.starts_with(&root)) || own.is_some_and(|d| d.starts_with(&root) || root.starts_with(&d)) {
        return Err(format!("COMMONTY_PREVIEW_HOME {} holds or is the person's own folders", root.display()));
    }
    Ok(root)
}

/// Before any thread or window: the app's folders moved into the preview's.
/// The person's screen and sound stay theirs to use
pub fn isolate() {
    if !on() { return; }
    let root = root(std::env::var_os("COMMONTY_PREVIEW_HOME"), std::env::var_os("HOME"), std::env::var_os("XDG_DATA_HOME")).unwrap_or_else(|e| fail(e));
    if let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        if let Some(w) = std::env::var_os("WAYLAND_DISPLAY").filter(|w| !w.is_empty()) { std::env::set_var("WAYLAND_DISPLAY", run.join(w)); }
        if std::env::var_os("PULSE_SERVER").is_none() { std::env::set_var("PULSE_SERVER", format!("unix:{}", run.join("pulse/native").display())); }
        if std::env::var_os("PIPEWIRE_RUNTIME_DIR").is_none() { std::env::set_var("PIPEWIRE_RUNTIME_DIR", &run); }
    }
    for (k, dir) in crate::headless::folders(&root) {
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| fail(format!("{}: {e}", dir.display())));
        std::env::set_var(k, dir);
    }
    commonty_git::local_only();
    eprintln!("{FLAG}: everything is in {}; its PIN is {PIN}", root.display());
}

pub(crate) fn nowhere() -> commonty_app_device::signin::Config {
    commonty_app_device::signin::Config {
        transport: std::sync::Arc::new(commonty_accounts::transport::Http::new(NOWHERE)),
        owner: Some([7; 32]),
        admins: Vec::new(),
        boxes: Vec::new(),
        mail_url: None,
        mail_keys: Vec::new(),
        names_key: None,
        users_url: None,
        storage_url: None,
        storage_key: None,
        transport_relays: Vec::new(),
        domain: "commonty.org".into(),
    }
}

/// The made-up device of this folder, made at the first start, and unlocked
pub fn device(dir: &Path) -> Device {
    use commonty_storage::client::Client;
    if crate::preview_family::here(dir) { return crate::preview_family::device(dir, PIN).unwrap_or_else(|e| fail(format!("its two people: {e}"))); }
    // a folder from before there were two: as it was made
    let storage = dir.join(commonty_app_device::device::STORAGE);
    let made = dir.join("preview-made");
    if !made.exists() {
        let keys = commonty_storage::keys::Keys::generate().unwrap_or_else(|e| fail(format!("keys: {e}")));
        let mut c = Client::create(&storage, "laptop", keys.clone()).unwrap_or_else(|e| fail(format!("storage: {e}")));
        for (i, b) in ["box1", "box2", "box3"].iter().enumerate() {
            c.add_box(&dir.join(b), &format!("r{i}"), &format!("h{i}"), b).unwrap_or_else(|e| fail(format!("a box: {e}")));
        }
        c.save().unwrap_or_else(|e| fail(format!("storage: {e}")));
        drop(c);
        // as a device from before keys of its own: the first unlock makes them, under the PIN
        for f in ["recovery-pending", "account", "ring", "device-key", "inbox-key"] { let _ = std::fs::remove_file(storage.join(f)); }
        std::fs::write(storage.join("key"), keys.master()).unwrap_or_else(|e| fail(e));
        let bound = commonty_app_device::signin::Bound { username: "preview".into(), account: "5a".repeat(32), joining: false, guest: false };
        commonty_app_device::signin::write_bound(dir, &bound).unwrap_or_else(|e| fail(e));
    }
    let d = Device::with_parts(dir, Box::new(commonty_app_keystore::FileStore::new(dir.join("keys"))), nowhere(), None, None);
    d.unlock_now(Some(PIN), &|_| Ok(())).unwrap_or_else(|e| fail(format!("the unlock: {e}")));
    std::fs::write(&made, b"").unwrap_or_else(|e| fail(e));
    d
}

/// The world's photos put into the library, a few at a time, as the person
/// would add them; one added before is not added again
pub fn fill(app: tauri::AppHandle) {
    if !on() { return; }
    let Some(home) = std::env::var_os("COMMONTY_PREVIEW_HOME").map(PathBuf::from) else { return };
    std::thread::spawn(move || {
        let world = home.join("world");
        let list: Vec<Value> = commonty_storage::kept::read(&world.join("world.json")).map_err(|e| e.to_string()).and_then(|b| b.ok_or("no list".to_string())).and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).map_err(|e| e.to_string())).unwrap_or_else(|e| { eprintln!("{FLAG}: no made-up photos in {}: {e}", world.display()); Vec::new() });
        let (device, at) = (app.state::<Device>(), home.join("filled"));
        // Ada's, which are in no library of the other's
        let (hers, list): (Vec<_>, Vec<_>) = list.into_iter().enumerate().partition(|(n, _)| n % 400 == 7);
        let [mut hers, list] = [hers, list].map(|l| l.into_iter().map(|(_, v)| v).collect::<Vec<Value>>());
        let from: usize = commonty_storage::kept::read(&at).unwrap_or_else(|e| { eprintln!("{FLAG}: how far it was cannot be read: {e}"); None }).and_then(|b| String::from_utf8_lossy(&b).trim().parse().ok()).unwrap_or(0);
        for (n, some) in list.chunks(AT_ONCE).enumerate().skip(from / AT_ONCE) {
            while device.this_sitting().is_none() { std::thread::sleep(std::time::Duration::from_secs(1)); }
            let ids = match put(&device, &world, some) { Ok(ids) => ids, Err(e) => { eprintln!("{FLAG}: {e}"); std::thread::sleep(std::time::Duration::from_secs(1)); continue; } };
            // beside the rest, which does not wait for it
            if n == from / AT_ONCE {
                let (app, world, hers) = (app.clone(), world.clone(), std::mem::take(&mut hers));
                std::thread::spawn(move || {
                    let said = crate::preview_family::share(&app.state::<Device>(), PIN, &ids, &|| files_of(&world, &hers));
                    eprintln!("{FLAG}: the shared album: {}", said.err().unwrap_or("there".into()));
                    crate::tell::changed(&app, &["photos"]);
                });
            }
            let done = (n + 1) * AT_ONCE;
            let _ = std::fs::write(&at, done.min(list.len()).to_string());
            crate::tell::changed(&app, &["photos"]);
            eprintln!("{FLAG}: {} of {} photos", done.min(list.len()), list.len());
        }
        // what follows an unlock, once there are photos: they are looked at for search and People, with the models
        // fetched beforehand (tests/photos/preview/models.py)
        commonty_app_looks::BY_ITSELF.store(true, std::sync::atomic::Ordering::SeqCst);
        device.after_unlock();
    });
}

fn put(device: &Device, world: &Path, some: &[Value]) -> Result<Vec<String>, String> {
    let text = |v: &Value, k: &str| v[k].as_str().map(String::from);
    let mut files = Vec::new();
    for v in some {
        let file = text(v, "file").ok_or("a photo with no file")?;
        // the world's own folder alone
        if file.split('/').any(|p| p.is_empty() || p == "..") { return Err(format!("not a file of the world: {file}")); }
        let given = Given { caption: text(v, "caption"), favourite: v["favourite"] == true, ..Given::default() };
        let name = file.rsplit('/').next().unwrap_or(&file).to_string();
        files.push(Bring::Whole(Upload { name, bytes: std::fs::read(world.join(&file)).map_err(|e| format!("{file}: {e}"))?, from: Some("added".into()), modified: v["taken"].as_i64().unwrap_or(0), given }));
    }
    let (added, _) = device.photos_bring_with(files, true)?;
    let mut shown = Vec::new();
    for (v, (a, ..)) in some.iter().zip(&added) {
        match a {
            Added::Failed(e) => eprintln!("{FLAG}: {}: {e}", v["file"]),
            Added::Entry { id, .. } => {
                for album in v["albums"].as_array().into_iter().flatten().filter_map(Value::as_str) { device.photos_album_named_add(album, &[*id])?; }
                for (k, what) in [("hidden", "hide"), ("archived", "archive"), ("trashed", "trash")] {
                    if v[k] == true { device.photos(&json!({ "do": "many", "what": what, "ids": [hex::encode(id)] }))?; }
                }
                if !["hidden", "archived", "trashed"].iter().any(|k| v[k] == true) { shown.push(hex::encode(id)); }
                // an edited copy beside it, as the editor saves one
                if v["edit"].is_object() { device.photos(&json!({ "do": "copy", "id": hex::encode(id), "recipe": v["edit"] }))?; }
            }
        }
    }
    Ok(shown)
}

// names, bytes and times, as the library takes them
fn files_of(world: &Path, some: &[Value]) -> Vec<(String, Vec<u8>, i64)> {
    some.iter().filter_map(|v| { let f = v["file"].as_str().filter(|f| !f.contains('/'))?; Some((f.to_string(), commonty_storage::kept::read(&world.join(f)).unwrap_or_else(|e| { eprintln!("{FLAG}: {f}: {e}"); None })?, v["taken"].as_i64()?)) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_never_opens_what_the_persons_own_app_keeps() {
        let t = tempfile::tempdir().unwrap();
        let (home, own) = (t.path().join("home"), t.path().join("home/.local/share/org.commonty.app"));
        for d in [&own, &own.join("in"), &t.path().join("home/try")] { std::fs::create_dir_all(d).unwrap(); }
        let ask = |p: &Path, data: Option<&Path>| root(Some(p.into()), Some(home.clone().into()), data.map(Into::into));
        assert!(ask(&home.join("try"), None).is_ok());
        for bad in [t.path(), &home, &home.join(".local/share"), &own, &own.join("in"), &home.join("none"), Path::new("try")] { assert!(ask(bad, None).is_err(), "{}", bad.display()); }
        std::fs::create_dir_all(t.path().join("else/org.commonty.app")).unwrap();
        assert!(ask(&t.path().join("else"), Some(&t.path().join("else"))).is_err());
        assert!(root(None, None, None).is_err());
    }

    #[test]
    fn the_previews_device_reaches_no_address() {
        let c = nowhere();
        assert!(c.mail_url.is_none() && c.users_url.is_none() && c.storage_url.is_none() && c.boxes.is_empty() && c.transport_relays.is_empty());
    }
}
