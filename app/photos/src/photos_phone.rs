//! Backup from this phone (photos.md, Backup): new photos and videos in the
//! folders of the phone's gallery that are chosen go up by themselves while
//! Commonty is unlocked, on the screen or not. The camera's folder is chosen
//! at first; Wi-Fi only and charging only are the person's settings. It goes
//! one way, and nothing on the phone is changed or deleted.
//!
//! How new files are told from sent ones is the apps' shared part
//! (commonty-shared-take, watched.rs). A file is known by its place on the
//! phone, not by the gallery's number for it, which changes when the phone
//! makes its list anew. What the phone does is behind `Phone`, so all of this
//! is tested without one.
#[allow(unused_imports)]
use crate::prelude::*;
use crate::photos_backup::Running;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_photos_store::Added;
use commonty_shared_take::picked::Picked;
use commonty_shared_take::watched::{From, New, Progress, Take, Watched};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A photo or video the phone's gallery lists
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed {
    /// Where it is on the phone ("DCIM/Camera"), and its name there
    pub folder: PathBuf,
    pub name: String,
    pub uri: String,
    /// None while it is being written
    pub size: Option<u64>,
    pub modified: i64,
}

/// What the phone says now
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    /// The gallery may be read: "all", "some" (only what the person picked) or "none"
    pub allowed: String,
    pub unmetered: bool,
    pub charging: bool,
    /// The phone's battery saver is on
    pub saver: bool,
    /// Another one when anything in the gallery changed; empty where the phone has none
    pub mark: String,
    /// It lists no file before it is whole (Android 10 on)
    pub whole: bool,
}

pub trait Phone {
    fn now(&self) -> Result<Now, String>;
    /// The gallery, the newest first
    fn list(&self) -> Result<Vec<Listed>, String>;
    fn open(&self, uri: &str) -> Picking;
    /// The phone's own key, where it sends while locked too (photos_locked.rs).
    /// An error is not none: what was sent while locked is then not known
    fn keys(&self) -> Result<Option<&dyn crate::photos_locked::Keys>, String> { Ok(None) }
    /// The phone's own key goes, and nothing it sealed opens again
    fn forget_key(&self) -> Result<(), String> { Err("this phone keeps no key of its own".into()) }
    /// The phone is told when to send while Commonty is locked
    fn plan(&self, _: &Plan) -> Result<(), String> { Ok(()) }
}
/// When the phone sends by itself: the person's settings, and how much there
/// is to send now
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Plan {
    pub on: bool,
    pub wifi: bool,
    pub charging: bool,
    pub files: usize,
    pub bytes: u64,
}
/// Opens one of the gallery's files, each time from its start
pub type Picking = Arc<dyn Fn() -> std::io::Result<std::fs::File> + Send + Sync>;

// the person's settings, sealed on this phone (what was sent is kept apart)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) on: bool,
    pub(crate) wifi: bool,
    pub(crate) charging: bool,
    // folders seen and not chosen; every other one seen is backed up
    pub(crate) off: BTreeSet<PathBuf>,
}
impl Default for Settings {
    fn default() -> Settings { Settings { on: false, wifi: true, charging: false, off: BTreeSet::new() } }
}
pub(crate) const SETTINGS: &str = "phone";
pub(crate) const SENT: &str = "phone-sent";
// one change of them at a time
static KEEPING: Mutex<()> = Mutex::new(());

// the gallery as last listed, in this sitting's memory
#[derive(Clone, Default)]
struct Gallery { mark: String, listed: Arc<Vec<Listed>> }
impl OfSitting for Gallery { const APP: &'static str = "photos"; }

// the camera's own folder, under any of the names phones give it
pub(crate) fn camera(folder: &Path) -> bool {
    let mut parts = folder.iter().map(|p| p.to_string_lossy().to_ascii_lowercase()).skip_while(|p| p != "dcim");
    parts.next().is_some() && !parts.next().is_some_and(|p| p.starts_with("screen") || p.starts_with('.'))
}

pub(crate) fn read<T: Default + for<'a> Deserialize<'a>>(device: &Device, name: &str) -> Result<T, String> {
    let p = crate::photos::library_of(device)?;
    let kept = p.read().local(name)?;
    match kept {
        Some(b) => serde_json::from_slice(&b).map_err(|e| format!("this phone's backup does not read: {e}")),
        None => Ok(T::default()),
    }
}
pub(crate) fn change<T: Default + Serialize + for<'a> Deserialize<'a>>(device: &Device, name: &str, f: impl FnOnce(&mut T)) -> Result<T, String> {
    let _one = KEEPING.lock().unwrap_or_else(|e| e.into_inner());
    let mut v: T = read(device, name)?;
    f(&mut v);
    let bytes = serde_json::to_vec(&v).map_err(|e| e.to_string())?;
    crate::photos::library_of(device)?.read().put_local(name, &bytes)?;
    Ok(v)
}

// the gallery, listed again only when something in it changed; and folders
// not seen before: the camera's are backed up, others wait for the person.
// The second is whether it was listed anew
fn gallery(device: &Device, sitting: &Sitting, phone: &dyn Phone, now: &Now) -> Result<(Arc<Vec<Listed>>, bool), String> {
    if now.allowed == "none" { return Ok(Default::default()); }
    let kept = sitting.memory(|g: &mut Gallery| g.clone()).ok_or("locked")?;
    if !now.mark.is_empty() && kept.mark == now.mark { return Ok((kept.listed, false)); }
    let listed = Arc::new(phone.list()?);
    let sent: Watched = read(device, SENT)?;
    let folders: BTreeSet<&PathBuf> = listed.iter().map(|l| &l.folder).collect();
    let new: Vec<PathBuf> = folders.into_iter().filter(|f| !sent.folders().contains(f)).cloned().collect();
    if !new.is_empty() {
        // not chosen before they are known: none goes up in between
        change(device, SETTINGS, |s: &mut Settings| s.off.extend(new.iter().filter(|f| !camera(f)).cloned()))?;
        change(device, SENT, |w: &mut Watched| w.add(new))?;
    }
    sitting.memory(|g: &mut Gallery| *g = Gallery { mark: now.mark.clone(), listed: listed.clone() });
    Ok((listed, true))
}

// why nothing goes up now, if so
pub(crate) fn waits(wifi: bool, charging: bool, now: &Now) -> Option<&'static str> {
    if wifi && !now.unmetered { Some("wifi") } else if charging && !now.charging { Some("charging") } else if now.saver && !now.charging { Some("saver") } else { None }
}

fn planned(device: &Device, sitting: &Sitting, phone: &dyn Phone) -> Result<(), String> {
    let s: Settings = read(device, SETTINGS)?;
    let mut plan = Plan { on: s.on, wifi: s.wifi, charging: s.charging, ..Plan::default() };
    if s.on {
        let (listed, _) = gallery(device, sitting, phone, &phone.now()?)?;
        // with the folders just seen
        crate::photos_locked::chosen(device, phone)?;
        let (s, sent): (Settings, Watched) = (read(device, SETTINGS)?, read(device, SENT)?);
        let pending = sitting.memory(|p: &mut crate::photos_locked::Pending| p.clone()).ok_or("locked")?;
        for (l, size) in listed.iter().filter_map(|l| Some((l, l.size?))) {
            let path = l.folder.join(&l.name);
            if s.off.contains(&l.folder) || sent.has(&path, size, l.modified) { continue; }
            let this = (path, size, l.modified);
            if pending.all.contains(&this) && !pending.begun.contains(&this) { continue; }
            plan.files += 1;
            plan.bytes += size;
        }
    }
    phone.plan(&plan)
}

// the person's change. `writing`: right before the setting is written, with
// the old choice gone (tests)
pub(crate) fn set(device: &Device, phone: &dyn Phone, action: &Value, writing: impl FnOnce()) -> Result<Value, String> {
    device.photos_unlocked()?;
    let sent: Watched = read(device, SENT)?;
    let folder = action["at"].as_u64().and_then(|at| sent.folders().get(at as usize)).cloned();
    // the camera's own folder is one of the list, to turn off as any other,
    // also on a phone that has taken no photo yet
    if action["on"] == true { change(device, SENT, |w: &mut Watched| w.add(vec!["DCIM/Camera".into()]))?; }
    // "saved" is said once it holds for a locked phone too
    // and a file the unlocked backup has begun stops first
    let changed = || if let Some(sitting) = device.this_sitting() { sitting.memory(|c: &mut Changes| c.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst)); };
    changed();
    let set = crate::photos_locked::chosen_anew(device, phone, || { writing(); change(device, SETTINGS, |s: &mut Settings| {
        if let Some(v) = action["on"].as_bool() { s.on = v; }
        if let Some(v) = action["wifi"].as_bool() { s.wifi = v; }
        if let Some(v) = action["charging"].as_bool() { s.charging = v; }
        match (folder, action["chosen"].as_bool()) {
            (Some(f), Some(true)) => { s.off.remove(&f); }
            (Some(f), Some(false)) => { s.off.insert(f); }
            _ => {}
        }
    }).map(|_| ()) });
    // and one begun since, by what was set until just now
    changed();
    set?;
    // its jobs as they are to be now: one that runs ends
    if let Some(sitting) = device.this_sitting() {
        if let Err(e) = planned(device, &sitting, phone) { eprintln!("photos: sending while locked is not planned yet: {e}"); }
    }
    device.phone_backup_view(phone)
}

pub trait PhotosPhoneExt {
    fn phone_backup_view(&self, phone: &dyn Phone) -> Result<Value, String>;
    fn phone_backup_set(&self, phone: &dyn Phone, action: &Value) -> Result<Value, String>;
    fn phone_backup_pass(&self, phone: &dyn Phone, now: i64);
}

impl PhotosPhoneExt for Device {
    /// The settings, the gallery's folders and how far the backup is. `anew`:
    /// the phone just let the gallery be read, or something in it changed, so
    /// a pass is due now.
    fn phone_backup_view(&self, phone: &dyn Phone) -> Result<Value, String> {
        self.photos_unlocked()?;
        let sitting = self.this_sitting().ok_or("locked")?;
        let now = phone.now()?;
        let (listed, anew) = gallery(self, &sitting, phone, &now)?;
        let (s, sent): (Settings, Watched) = (read(self, SETTINGS)?, read(self, SENT)?);
        let running = sitting.memory(|r: &mut Running| r.0.on).ok_or("locked")?;
        let (mut total, mut there) = (0, 0);
        let mut counts = std::collections::BTreeMap::<&Path, usize>::new();
        for l in listed.iter() {
            *counts.entry(&l.folder).or_default() += 1;
            if s.off.contains(&l.folder) { continue; }
            total += 1;
            there += usize::from(l.size.is_some_and(|n| sent.has(&l.folder.join(&l.name), n, l.modified)));
        }
        let mut folders: Vec<Value> = sent.folders().iter().enumerate().filter_map(|(at, f)| {
            let count = counts.get(f.as_path())?;
            let name = f.file_name().map_or_else(|| "Phone storage".into(), |n| n.to_string_lossy().into_owned());
            Some(json!({ "at": at, "name": name, "camera": camera(f), "count": count, "on": !s.off.contains(f) }))
        }).collect();
        // what a locked phone could not send, while it is on its way from here
        let gave_up = sitting.memory(|p: &mut crate::photos_locked::Pending| p.gave_up.clone()).ok_or("locked")?;
        let gave_up: Vec<Value> = gave_up.iter().filter_map(|g| {
            let (path, size, modified) = g.named();
            let still = listed.iter().any(|l| l.size == Some(size) && l.modified == modified && l.folder.join(&l.name) == path && !s.off.contains(&l.folder));
            (still && !sent.has(&path, size, modified)).then(|| json!({ "name": path.file_name().map(|n| n.to_string_lossy()), "why": g.why }))
        }).collect();
        // the camera first, then those with the most in them
        folders.sort_by_key(|f| (!f["camera"].as_bool().unwrap_or(false), std::cmp::Reverse(f["count"].as_u64())));
        Ok(json!({ "phone": true, "allowed": now.allowed, "on": s.on, "wifi": s.wifi, "charging": s.charging, "folders": folders,
            "running": running, "anew": anew && s.on, "total": total, "there": there, "gaveUp": gave_up, "waits": waits(s.wifi, s.charging, &now) }))
    }

    /// `on`, `wifi`, `charging`, or the folder `at` with `chosen`.
    fn phone_backup_set(&self, phone: &dyn Phone, action: &Value) -> Result<Value, String> { set(self, phone, action, || ()) }

    /// Send what is new in the chosen folders. Quiet when it is off, when the
    /// phone is not on Wi-Fi or charging as asked, or while a pass goes on.
    fn phone_backup_pass(&self, phone: &dyn Phone, now: i64) {
        if self.photos_unlocked().is_err() || !crate::photos::used_here(self) { return; }
        let Some(sitting) = self.this_sitting() else { return };
        // one pass at a time, and none beside a run while locked: such a one
        // ends at its next part
        let Some(_one) = Passing::begin(&sitting) else { return };
        let _turn = match crate::photos_locked::turn(&self.dir, true) {
            Ok(turn) => turn,
            Err(e) => return eprintln!("photos: no backup from this phone now: {e}"),
        };
        // first what became of the files sent while locked; and the phone told
        // before anything goes up, as this pass may be cut short
        let locked = || {
            match phone.keys() {
                Ok(Some(keys)) => if !self.phone_locked_settle(phone, keys, now.max(0) as u64) { return false; },
                Ok(None) => {}
                Err(e) => { eprintln!("photos: no backup from this phone now: {e}"); return false; }
            }
            if let Err(e) = planned(self, &sitting, phone) { eprintln!("photos: sending while locked is not planned yet: {e}"); }
            true
        };
        if !locked() { return; }
        let once = || {
            // off, nothing of the gallery is read
            if !read::<Settings>(self, SETTINGS)?.on { return Ok(true); }
            let is = phone.now()?;
            let (listed, _) = gallery(self, &sitting, phone, &is)?;
            // read after it: the folders just seen are in both
            let changes = sitting.memory(|c: &mut Changes| c.clone()).ok_or("locked")?.0;
            let was = changes.load(std::sync::atomic::Ordering::SeqCst);
            let here = sitting.clone();
            let goes: crate::photos::Goes = Arc::new(move || here.now() && changes.load(std::sync::atomic::Ordering::SeqCst) == was);
            let (set, mut sent) = (read(self, SETTINGS)?, read::<Watched>(self, SENT)?);
            let app = Backup { device: self, sitting: &sitting, phone, set, goes };
            if app.may() { sent.pass(now, &InGallery { listed: &listed, app: &app, whole: is.whole }, &app); }
            // set otherwise while it ran: once more, as it is set now
            Ok::<_, String>(!sitting.now() || ((app.goes)() && read::<Settings>(self, SETTINGS)? == app.set))
        };
        loop {
            match once() {
                Ok(true) => return,
                // what a locked phone goes by too
                Ok(false) => if !locked() { return; },
                Err(e) => return eprintln!("photos: no backup from this phone now: {e}"),
            }
        }
    }
}

// how often the person set the backup otherwise in this sitting
#[derive(Clone, Default)]
struct Changes(Arc<std::sync::atomic::AtomicU64>);
impl OfSitting for Changes { const APP: &'static str = "photos"; }

// A pass goes on for this sitting
#[derive(Clone, Default)]
struct Pass(bool);
impl OfSitting for Pass {
    const APP: &'static str = "photos";
}
struct Passing<'a>(&'a Sitting);
impl Passing<'_> {
    fn begin(sitting: &Sitting) -> Option<Passing<'_>> {
        sitting.memory(|p: &mut Pass| !std::mem::replace(&mut p.0, true))?.then_some(Passing(sitting))
    }
}
impl Drop for Passing<'_> {
    fn drop(&mut self) { self.0.memory(|p: &mut Pass| p.0 = false); }
}

struct Backup<'a> { device: &'a Device, sitting: &'a Sitting, phone: &'a dyn Phone, set: Settings, goes: crate::photos::Goes }
impl Backup<'_> {
    // as set when the pass began: a change ends it, and the next one follows
    fn may(&self) -> bool {
        self.set.on && read::<Settings>(self.device, SETTINGS).is_ok_and(|s| s == self.set)
            && self.phone.now().is_ok_and(|n| n.allowed != "none" && waits(self.set.wifi, self.set.charging, &n).is_none())
    }
}
impl Take for Backup<'_> {
    // the gallery lists photos and videos alone
    fn wants(&self, _: &Path) -> bool { true }
    fn going(&self) -> bool { self.sitting.now() && self.device.photos_unlocked().is_ok() && self.may() }
    fn take(&self, n: New) -> Result<(), String> {
        let name = n.file.name.clone();
        let one = crate::photos::to_bring(n.file, "Backed up from this phone").map_err(|e| format!("{name}: {e}"))?;
        match self.device.photos_bring_while(vec![one], true, false, self.goes.clone())?.0.pop().ok_or("nothing added")?.0 { Added::Entry { .. } => Ok(()), Added::Failed(e) => Err(e) }
    }
    fn keep(&self, known: &Watched) {
        // for a locked phone too, which needs no unlock to be told
        if let Err(e) = self.phone.keys().and_then(|keys| keys.map_or(Ok(()), |keys| crate::photos_locked::noted(&self.device.dir, keys, known))) {
            eprintln!("photos: what was backed up is not noted for a locked phone yet: {e}");
        }
        if let Err(e) = change(self.device, SENT, |w: &mut Watched| w.learn(known)) { eprintln!("photos: what was backed up is not noted yet: {e}"); }
    }
    fn progress(&self, now: &Progress) {
        // how many and why, never which
        if !now.on && now.total > 0 {
            let why = now.failed.first().and_then(|e| e.rsplit(": ").next()).unwrap_or_default();
            eprintln!("photos: backup from this phone: {} of {} looked at, {} not taken {why}", now.done, now.total, now.failed.len());
        }
        self.sitting.memory(|r: &mut Running| r.0 = now.clone());
    }
}

struct InGallery<'a> { listed: &'a [Listed], app: &'a Backup<'a>, whole: bool }
impl From for InGallery<'_> {
    // a photo just taken goes up at once, not at the next look
    fn settled(&self) -> i64 { if self.whole { 0 } else { commonty_shared_take::watched::SETTLED } }
    fn files(&self, folder: &Path) -> Option<Vec<New>> {
        if self.app.set.off.contains(folder) { return None; }
        // sent while locked, and waiting to be filed in (photos_locked.rs)
        let pending = self.app.sitting.memory(|p: &mut crate::photos_locked::Pending| p.clone())?.all;
        let waits = |l: &Listed| l.size.is_some_and(|n| pending.contains(&(l.folder.join(&l.name), n, l.modified)));
        Some(self.listed.iter().filter(|l| l.folder == folder && !waits(l)).map(|l| {
            let open = self.app.phone.open(&l.uri);
            New { path: l.folder.join(&l.name), file: Picked::new(l.name.clone(), l.size, l.modified, move || open()) }
        }).collect())
    }
}

/// A pass on a thread of its own
#[cfg(target_os = "android")]
pub fn send(device: &Device) {
    device.behind("photos", |s| s.device().phone_backup_pass(&ThisPhone::unlocked(&s.device().dir), commonty_app_device::device::now() as i64));
}

/// `f` with the phone this is, the app unlocked; nothing on a computer
pub(crate) fn on_a_phone(dir: &Path, f: impl FnOnce(&dyn Phone)) {
    #[cfg(target_os = "android")]
    f(&ThisPhone::unlocked(dir));
    #[cfg(target_os = "ios")]
    f(&crate::photos_iphone::ThisPhone::unlocked(dir));
    #[cfg(all(test, unix, not(any(target_os = "android", target_os = "ios"))))]
    if let Some(phone) = tests::HERE.lock().unwrap().get(dir).cloned() { f(&*phone); }
    #[cfg(not(any(target_os = "android", target_os = "ios", all(test, unix))))]
    let _ = (dir, f);
}

/// The phone itself (app/android, Phone.kt)
#[cfg(target_os = "android")]
pub struct ThisPhone {
    dir: PathBuf,
    // an unlocked app makes the key where there is none
    makes: bool,
    key: std::cell::OnceCell<Result<Option<crate::photos_locked::Sealing>, String>>,
}
#[cfg(target_os = "android")]
impl ThisPhone {
    pub fn unlocked(dir: &Path) -> ThisPhone { ThisPhone { dir: dir.into(), makes: true, key: Default::default() } }
    /// As the phone's own job sees it, with no way to the device
    pub fn locked(dir: &Path) -> ThisPhone { ThisPhone { dir: dir.into(), makes: false, key: Default::default() } }

    fn key(&self) -> Result<Option<crate::photos_locked::Sealing>, String> {
        use commonty_app_keystore::{AndroidStore, Error, KeyStore};
        const NAME: &str = "phone";
        let place = self.dir.join("photos").join("locked");
        let store = AndroidStore::for_photos(place.clone());
        match store.get(NAME, None) {
            Ok(Some(k)) => if let Ok(k) = <[u8; 32]>::try_from(k.as_slice()) { return Ok(Some(crate::photos_locked::Sealing(k.into()))); },
            Ok(None) => {}
            // the Keystore has let go of its key: what it sealed is no use
            Err(Error::Gone) => eprintln!("photos: the phone's own key is gone"),
            Err(e) => return Err(e.to_string()),
        }
        if !self.makes { return Ok(None); }
        let k = zeroize::Zeroizing::new(commonty_storage::crypto::random_bytes::<32>().map_err(|e| e.to_string())?);
        std::fs::create_dir_all(&place).map_err(|e| e.to_string())?;
        store.put(NAME, &k[..], None).map_err(|e| e.to_string())?;
        Ok(Some(crate::photos_locked::Sealing(k)))
    }
}
#[cfg(target_os = "android")]
impl Phone for ThisPhone {
    fn now(&self) -> Result<Now, String> {
        let v = commonty_app_device::android::gallery_now()?;
        Ok(Now { allowed: v["allowed"].as_str().unwrap_or("none").into(), unmetered: v["unmetered"] == true, charging: v["charging"] == true, saver: v["saver"] == true,
            mark: v["mark"].as_str().unwrap_or_default().into(), whole: v["whole"] == true })
    }
    fn list(&self) -> Result<Vec<Listed>, String> { listed(&commonty_app_device::android::gallery()?) }
    fn open(&self, uri: &str) -> Picking {
        let uri = uri.to_string();
        Arc::new(move || commonty_app_device::android::gallery_open(&uri))
    }
    fn keys(&self) -> Result<Option<&dyn crate::photos_locked::Keys>, String> {
        let key = self.key.get_or_init(|| self.key()).as_ref().map_err(String::clone)?;
        Ok(key.as_ref().map(|k| k as &dyn crate::photos_locked::Keys))
    }
    fn forget_key(&self) -> Result<(), String> { commonty_app_keystore::AndroidStore::forget_photos().map_err(|e| e.to_string()) }
    fn plan(&self, plan: &Plan) -> Result<(), String> { commonty_app_device::android::photos_plan(&json!(plan)) }
}

// what Phone.gallery answers: {"files": [[uri, folder, name, size, modified], ..]}
#[cfg(any(target_os = "android", test))]
fn listed(v: &Value) -> Result<Vec<Listed>, String> {
    Ok(v["files"].as_array().ok_or("an odd answer from the phone")?.iter().filter_map(|f| {
        Some(Listed { uri: f[0].as_str()?.into(), folder: f[1].as_str()?.trim_matches('/').into(), name: f[2].as_str()?.into(),
            size: f[3].as_u64().filter(|n| *n > 0), modified: f[4].as_i64().unwrap_or(0) })
    }).collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // the phone that a device is in a test, by the device's folder
    #[cfg(unix)]
    pub(crate) static HERE: std::sync::Mutex<std::collections::BTreeMap<PathBuf, Arc<crate::e2e::APhone>>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

    #[test]
    fn the_cameras_folder_is_known_by_where_phones_keep_it() {
        for yes in ["DCIM/Camera", "DCIM", "dcim/100ANDRO", "1A2B-3C4D/DCIM/Camera"] { assert!(camera(Path::new(yes)), "{yes}"); }
        for no in ["DCIM/Screenshots", "Pictures", "Pictures/Screenshots", "Download", "", "WhatsApp/Media", "DCIM/.thumbnails"] { assert!(!camera(Path::new(no)), "{no}"); }
    }

    #[test]
    fn what_the_phone_lists_is_read_and_a_file_being_written_has_no_size() {
        let v = json!({ "files": [["content://m/1", "DCIM/Camera/", "a.jpg", 5, 9], ["content://m/2", "DCIM/Camera/", "b.mp4", 0, 9], ["content://m/3", null, "c", 1, 1]] });
        let got = listed(&v).unwrap();
        assert_eq!(got.iter().map(|l| (l.folder.join(&l.name), l.size)).collect::<Vec<_>>(), [("DCIM/Camera/a.jpg".into(), Some(5)), ("DCIM/Camera/b.mp4".into(), None)]);
        assert!(listed(&json!({})).is_err());
    }
}
