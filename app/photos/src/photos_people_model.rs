//! The model that tells People's faces apart, on this device: its files
//! fetched by hash, the person's own one taken in, and its process, which
//! looks (docs/design/photos-people.md). Linux and 64-bit phones; another
//! device shows what these found, and says so in Settings. On a phone there
//! is no other process to be had, so it looks within the app, and only with a
//! model of Commonty's list.
use crate::photos::{library_of, parts, Store as Blobs};
use crate::photos_parts::Part;
use crate::photos_people_look::{Blind, Eyes};
use commonty_ai_faces::models;
use commonty_ai_runtime::bring::{bring, lacking, Not};
use commonty_ai_runtime::fetch::{Fetch, Https};
use commonty_ai_runtime::list::ModelFile;
use commonty_ai_runtime::store::{self, Store};
use commonty_app_device::device::Device;
use commonty_photos_store::people;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Left free on the disk beside a model
const SPARE: u64 = 500_000_000;
/// How long what the system said of the network is taken as so
const NETWORK_FOR: Duration = Duration::from_secs(10);
/// A phone looks within the app
const WITHIN: bool = cfg!(all(target_os = "android", target_pointer_width = "64"));
/// Whether this device can look
fn can() -> bool {
    #[cfg(target_os = "android")]
    if commonty_app_device::android::is_tv() || !commonty_app_device::android::memory().is_some_and(|m| m >= MEMORY) { return false; }
    cfg!(target_os = "linux") || WITHIN
}
/// A phone with less is asked for too much: the default model takes half a gigabyte of it
#[cfg(target_os = "android")]
const MEMORY: u64 = 3_500_000_000;

#[derive(Clone, Default, PartialEq)]
enum Why {
    #[default]
    Nothing,
    /// the network costs money
    Wifi,
    Failed(String),
}

/// What is under way, while the library is open
pub(crate) struct Here {
    #[cfg(target_os = "linux")]
    worker: commonty_ai_device::worker::Worker,
    /// of what looks within the app: raised, it ends
    stop: Mutex<Arc<AtomicBool>>,
    /// one download at a time
    getting: AtomicBool,
    /// raised by the lock, the switch and another choice: what came since an older count ends
    turn: AtomicU64,
    got: AtomicU64,
    why: Mutex<Why>,
}

impl Default for Here {
    fn default() -> Here {
        Here {
            #[cfg(target_os = "linux")]
            worker: commonty_ai_device::worker::Worker::new(commonty_ai_device::worker::this_program()),
            stop: Mutex::default(),
            getting: AtomicBool::new(false),
            turn: AtomicU64::new(0),
            got: AtomicU64::new(0),
            why: Mutex::default(),
        }
    }
}

impl Here {
    fn end(&self) {
        self.turn.fetch_add(1, Ordering::SeqCst);
        std::mem::take(&mut *self.stop.lock().unwrap_or_else(PoisonError::into_inner)).store(true, Ordering::SeqCst);
        #[cfg(target_os = "linux")]
        self.worker.end();
    }
    fn why(&self, w: Why) { *self.why.lock().unwrap_or_else(PoisonError::into_inner) = w; }
}

impl Part for Here {
    // a picture may be in that process
    fn locked(&self) { self.end(); }
    // (never given one of Hidden's)
    fn hidden_closed(&self) {}
    #[cfg(test)]
    fn holds(&self, _: &[u8; 32]) -> bool { false }
}

/// What finds faces, which other parts of Photos use too
fn shared(device: &Device) -> Result<Store, String> { Store::new(&device.dir.join("models")).map_err(|e| e.to_string()) }
/// What compares them: in a folder of its own, where only the one in use and the next stay
fn own(device: &Device) -> Result<Store, String> { Store::new(&device.dir.join("models").join("people")).map_err(|e| e.to_string()) }

fn listed(id: &str) -> Option<models::Model> { models::all().into_iter().find(|m| m.file.sha256 == id) }

fn first() -> Result<String, String> { models::all().into_iter().next().map(|m| m.file.sha256).ok_or_else(|| "there is no model".into()) }

/// The one that looks, or will: the one chosen last
fn wanted(m: Option<&people::Model>) -> Result<String, String> {
    m.map_or_else(first, |m| Ok(m.next.clone().unwrap_or_else(|| m.using.clone())))
}

/// Whether the model's files are here; a file of the person's own only where it was given
fn here(device: &Device, id: &str) -> Result<bool, String> {
    let (a, b) = (shared(device)?, own(device)?);
    Ok(a.path(&models::finder()).is_some() && a.path(&models::points()).is_some() && numbers(&b, id).is_some())
}

fn numbers(own: &Store, id: &str) -> Option<ModelFile> {
    let f = match listed(id) {
        Some(m) => m.file,
        None => {
            let size = own.held().ok()?.into_iter().find(|h| h.sha256 == id)?.size;
            ModelFile { quant: String::new(), url: String::new(), sha256: id.into(), size, projector: None }
        }
    };
    own.path(&f).map(|_| f)
}

/// The files still to come are fetched behind the window; asked for again, it goes on from what came
fn get(device: &Device) -> Result<(), String> { get_from(device, || Box::new(Https::default()), commonty_app_device::metered::metered) }

fn get_from(device: &Device, source: fn() -> Box<dyn Fetch>, metered: fn() -> bool) -> Result<(), String> {
    let at = parts(device)?.of::<Here>();
    if at.getting.swap(true, Ordering::SeqCst) { return Ok(()); }
    let mine = at.clone();
    let began = device.behind("photos", move |s| {
        let network = Mutex::new((Instant::now(), metered()));
        let costs = || {
            let mut n = network.lock().unwrap_or_else(PoisonError::into_inner);
            if n.0.elapsed() > NETWORK_FOR { *n = (Instant::now(), metered()); }
            n.1
        };
        loop {
            let turn = mine.turn.load(Ordering::SeqCst);
            let same = || mine.turn.load(Ordering::SeqCst) == turn;
            let go = || s.now() && same() && !costs();
            mine.why(Why::Nothing);
            let done = fetch(s.device(), &*source(), &go, &mut |n| mine.got.store(n, Ordering::SeqCst));
            // another was chosen meanwhile: that one now
            if s.now() && !same() && crate::photos_switches::on(s.device(), crate::photos_people::KEY) { continue; }
            mine.why(match done {
                Err(Not::Now) if costs() => Why::Wifi,
                Err(Not::Failed(e)) => Why::Failed(e.to_string()),
                _ => Why::Nothing,
            });
            break;
        }
        mine.getting.store(false, Ordering::SeqCst);
    });
    if !began { at.getting.store(false, Ordering::SeqCst); return Err("locked".into()); }
    Ok(())
}

fn fetch(device: &Device, source: &dyn Fetch, go: &(dyn Fn() -> bool + Sync), told: &mut dyn FnMut(u64)) -> Result<(), Not> {
    let other = |e: String| Not::Failed(store::Error::Io(std::io::Error::other(e)));
    let id = wanted(people::model(&Blobs(device)).map_err(other)?.as_ref()).map_err(other)?;
    let (a, b) = (shared(device).map_err(other)?, own(device).map_err(other)?);
    let find = [models::finder(), models::points()];
    let compare: Vec<ModelFile> = listed(&id).map(|m| m.file).into_iter().collect();
    let more = lacking(&a, &find) + lacking(&b, &compare);
    if more > 0 && commonty_storage::boxes::disk_space(a.dir()).is_ok_and(|(free, _)| free < more + SPARE) {
        return Err(other(format!("{} MB more free space is needed", (more + SPARE) / 1_000_000)));
    }
    bring(&a, &find, source, go, told)?;
    let before: u64 = find.iter().map(|f| f.size).sum();
    bring(&b, &compare, source, go, &mut |n| told(before + n))
}

/// Only the files of the model in use and of the next stay
fn tidy(device: &Device, m: Option<&people::Model>) -> Result<(), String> {
    let (s, next) = (own(device)?, wanted(m)?);
    let stays = |id: &str| next == id || m.is_some_and(|m| m.using == id);
    for h in s.held().map_err(|e| e.to_string())?.iter().filter(|h| !stays(&h.sha256)) { s.remove(&h.sha256).map_err(|e| e.to_string())?; }
    // and what came of a download that is no longer wanted
    for l in models::all().iter().filter(|l| !stays(&l.file.sha256)) { s.remove(&l.file.sha256).map_err(|e| e.to_string())?; }
    Ok(())
}

/// The switch is off: nothing looks, and what was fetched goes. A file of the person's own stays: nobody could fetch it again
pub(crate) fn forget(device: &Device) -> Result<(), String> {
    parts(device)?.of::<Here>().end();
    let s = own(device)?;
    for l in models::all() { s.remove(&l.file.sha256).map_err(|e| e.to_string())?; }
    Ok(())
}

/// What looks for `model`, ready, for the runner. None: not on this device, or not yet, and then it is being fetched
pub fn eyes(device: &Device, model: &str) -> Result<Option<Box<dyn Eyes>>, String> {
    if !can() { return Ok(None); }
    let m = people::model(&Blobs(device))?;
    tidy(device, m.as_ref())?;
    if !here(device, model)? {
        if listed(model).is_some() { get(device)?; }
        return Ok(None);
    }
    if WITHIN { return within(device, model); }
    #[cfg(target_os = "linux")]
    return process::eyes(device, model).map(Some);
    #[cfg(not(target_os = "linux"))]
    Ok(None)
}

/// A file of the list, every byte of it checked against its hash
fn checked(s: &Store, f: &ModelFile) -> Result<std::path::PathBuf, String> { s.checked(f).map_err(|e| e.to_string()) }

/// As `eyes`, within the app: on a phone, and for its test
pub fn within(device: &Device, model: &str) -> Result<Option<Box<dyn Eyes>>, String> {
    use commonty_ai_faces::Ready;
    // a file of a person's own is opened in a process that is shut in, or not at all
    let Some(m) = listed(model) else { return Ok(None) };
    let stop = parts(device)?.of::<Here>().stop.lock().unwrap_or_else(PoisonError::into_inner).clone();
    // after the flag: a lock since then has raised it
    let sitting = device.this_sitting().ok_or("locked")?;
    let (a, b) = (shared(device)?, own(device)?);
    let read = |s: &Store, f: &ModelFile| std::fs::read(checked(s, f)?).map_err(|e| e.to_string());
    let threads = commonty_ai_runtime::cores().min(4);
    let ready = Ready::open(model, &read(&a, &models::finder())?, &read(&a, &models::points())?, read(&b, &m.file)?, Some((m.wants, m.likeness)), threads, stop.clone())?;
    Ok(Some(Box::new(Within { ready, stop, sitting })))
}

/// What looks within the app
struct Within {
    ready: commonty_ai_faces::Ready,
    stop: Arc<AtomicBool>,
    sitting: commonty_app_device::sitting::Sitting,
}

impl Eyes for Within {
    fn id(&self) -> &str { commonty_ai_faces::Faces::id(&self.ready) }
    fn look(&mut self, w: usize, h: usize, rgb: &[u8]) -> Result<Vec<commonty_ai_faces::Face>, Blind> {
        let over = || self.stop.load(Ordering::SeqCst) || !self.sitting.now();
        if over() { return Err(Blind::Gone("ended".into())); }
        let p = commonty_ai_faces::Picture::new(w, h, rgb).map_err(Blind::Photo)?;
        commonty_ai_faces::Faces::look(&mut self.ready, &p).map_err(|e| if self.stop.load(Ordering::SeqCst) { Blind::Gone(e) } else { Blind::Photo(e) })
    }
}

#[cfg(target_os = "linux")]
mod process {
    use super::*;
    use commonty_ai_device::worker::{FaceFiles, Turn};
    use commonty_ai_faces::Face;
    use commonty_app_device::sitting::Sitting;

    pub fn eyes(device: &Device, model: &str) -> Result<Box<dyn Eyes>, String> {
        let sitting = device.this_sitting().ok_or("locked")?;
        let (a, b) = (shared(device)?, own(device)?);
        let files = FaceFiles {
            id: model.into(),
            finder: checked(&a, &models::finder())?,
            points: checked(&a, &models::points())?,
            numbers: checked(&b, &numbers(&b, model).ok_or("the model is gone")?)?,
            known: listed(model).map(|m| (m.wants, m.likeness)),
        };
        let it = Process { at: parts(device)?.of::<Here>(), sitting, files };
        it.ready()?;
        Ok(Box::new(it))
    }

    struct Process {
        at: Arc<Here>,
        sitting: Sitting,
        files: FaceFiles,
    }

    impl Process {
        fn ready(&self) -> Result<Turn<'_>, String> {
            // the turn first: a lock after it ends it, whatever it is doing
            let turn = self.at.worker.turn();
            if !self.sitting.now() { return Err("locked".into()); }
            turn.faces(&self.files)?;
            Ok(turn)
        }
    }

    impl Eyes for Process {
        fn id(&self) -> &str { &self.files.id }
        fn look(&mut self, w: usize, h: usize, rgb: &[u8]) -> Result<Vec<Face>, Blind> {
            let turn = self.ready().map_err(Blind::Gone)?;
            turn.look(w, h, rgb).map_err(|e| if self.sitting.now() { Blind::Photo(e) } else { Blind::Gone(e) })
        }
    }

    // its memory is the computer's again once the runner has done
    impl Drop for Process {
        fn drop(&mut self) { self.at.worker.end(); }
    }
}

/// A file of the person's own, picked in the system's dialog: copied in, opened in the model's process, and chosen
/// only if it is a model for faces
#[cfg(target_os = "linux")]
pub fn give(device: &Device, file: &commonty_shared_take::picked::Picked) -> Result<Value, String> {
    use std::io::Read;
    const MOST: u64 = commonty_ai_device::MOST_MODEL as u64;
    let sitting = device.this_sitting().ok_or("locked")?;
    let size = file.size.ok_or("the file's size is not known")?;
    if size > MOST { return Err(format!("A model is at most {} MB", MOST / 1_000_000)); }
    let wrong = |e: std::io::Error| format!("The file could not be read: {e}");
    let sha256 = commonty_ai_runtime::sha256_of(&mut file.open().map_err(wrong)?.take(MOST + 1)).map_err(wrong)?;
    if listed(&sha256).is_some() { return choose(device, &sha256); }
    let (a, b) = (shared(device)?, own(device)?);
    let it = ModelFile { quant: String::new(), url: String::new(), sha256: sha256.clone(), size, projector: None };
    let had = b.path(&it).is_some();
    let tried = (|| {
        // (small, and asked for)
        bring(&a, &[models::finder(), models::points()], &Https::default(), &|| sitting.now(), &mut |_| ()).map_err(|e| match e { Not::Now => "locked".into(), Not::Failed(e) => e.to_string() })?;
        b.receive(&it, &mut file.open().map_err(wrong)?, &mut |_| ()).map_err(|e| e.to_string())?;
        let files = commonty_ai_device::worker::FaceFiles { id: sha256.clone(), finder: checked(&a, &models::finder())?, points: checked(&a, &models::points())?, numbers: checked(&b, &it)?, known: None };
        let at = parts(device)?.of::<Here>();
        // the turn first: a lock after it ends it
        let turn = at.worker.turn();
        if !sitting.now() { return Err("locked".into()); }
        let like = turn.faces(&files).map_err(|e| format!("This file is not a model that compares faces: {e}"));
        at.worker.end();
        like
    })();
    let like = match tried {
        Ok(l) => l,
        Err(e) => {
            if !had { b.remove(&sha256).map_err(|e| e.to_string())?; }
            return Err(e);
        }
    };
    let name: String = file.name.chars().filter(|c| !c.is_control()).take(80).collect();
    let about = people::Own { name, surely: like.map_or(0.0, |l| l.surely), maybe: like.map_or(0.0, |l| l.maybe) };
    people::choose(&Blobs(device), &sha256, Some(&about), commonty_app_device::device::now() as i64)?;
    chosen(device)
}
#[cfg(not(target_os = "linux"))]
pub fn give(_: &Device, _: &commonty_shared_take::picked::Picked) -> Result<Value, String> { Err("A model of your own needs a computer with Linux".into()) }

fn choose(device: &Device, id: &str) -> Result<Value, String> {
    let b = Blobs(device);
    let known = people::model(&b)?.is_some_and(|m| m.using == id || m.next.as_deref() == Some(id));
    if !known && listed(id).is_none() { return Err("not a model Commonty offers".into()); }
    people::choose(&b, id, None, commonty_app_device::device::now() as i64)?;
    chosen(device)
}

/// Another is wanted from here on: what the one before was doing ends
fn chosen(device: &Device) -> Result<Value, String> {
    let at = parts(device)?.of::<Here>();
    at.end();
    at.why(Why::Nothing);
    tidy(device, people::model(&Blobs(device))?.as_ref())?;
    if can() { get(device)?; }
    state(device)
}

/// What Settings shows
fn state(device: &Device) -> Result<Value, String> {
    let m = people::model(&Blobs(device))?;
    let id = wanted(m.as_ref())?;
    let at = parts(device)?.of::<Here>();
    let here = here(device, &id)?;
    let size = |id: &str| listed(id).map(|m| m.file.size);
    let mut all: Vec<Value> = models::all().iter().map(|m| json!({ "id": m.file.sha256, "name": m.name, "size": m.file.size })).collect();
    all.extend(m.iter().flat_map(|m| &m.own).map(|(id, o)| json!({ "id": id, "name": o.name, "own": true })));
    let why = at.why.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let done = people::looked(&Blobs(device), &id)?;
    let (mut seen, mut of) = (0, 0);
    for i in library_of(device)?.read().timeline().into_iter().filter(|i| !i.hidden && i.media != 1) {
        of += 1;
        seen += usize::from(done.contains(&hex::encode(i.id)));
    }
    Ok(json!({
        "on": crate::photos_switches::on(device, crate::photos_people::KEY),
        "looks": can(), "own": cfg!(target_os = "linux"), "chosen": id, "models": all, "here": here, "seen": seen, "of": of,
        "getting": at.getting.load(Ordering::SeqCst).then(|| json!({ "got": at.got.load(Ordering::SeqCst), "size": size(&id).unwrap_or(0) + models::finder().size + models::points().size })),
        "wifi": why == Why::Wifi, "failed": if let Why::Failed(e) = &why { Some(e) } else { None },
    }))
}

pub(crate) fn ask(device: &Device, what: &str, a: &Value) -> Result<Value, String> {
    match what {
        "peopleModel" => state(device),
        "peopleModelChoose" => choose(device, a["model"].as_str().ok_or("say which model")?),
        _ => Err("no such question of People".into()),
    }
}

// on the test device, which is unix-only
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::photos::PhotosExt;
    use commonty_app_device::testing::{alone, PIN};
    use std::io::Read;
    use std::sync::atomic::AtomicUsize;

    static ASKED: AtomicUsize = AtomicUsize::new(0);
    static COSTS: AtomicBool = AtomicBool::new(true);

    /// Says it is every file, and never ends
    struct Wrong;
    impl Fetch for Wrong {
        fn open(&self, _: &str, _: u64) -> std::io::Result<Box<dyn Read + Send>> {
            ASKED.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(std::io::repeat(7)))
        }
    }

    fn until(d: &Device, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        let began = Instant::now();
        loop {
            let s = d.photos(&json!({ "do": "peopleModel" })).unwrap();
            if s["getting"].is_null() && is(&s) { return s; }
            assert!(began.elapsed() < Duration::from_secs(30), "{what}: {s}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn photos_peoples_model_waits_for_wifi_and_is_only_the_file_the_list_names() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let get = || get_from(&d, || Box::new(Wrong), || COSTS.load(Ordering::SeqCst)).unwrap();
        get();
        until(&d, "it waits", |s| s["wifi"] == true);
        assert_eq!(ASKED.load(Ordering::SeqCst), 0, "nothing goes over a network that costs money");
        COSTS.store(false, Ordering::SeqCst);
        get();
        let s = until(&d, "it is refused", |s| s["failed"].is_string());
        assert_eq!((s["here"].clone(), ASKED.load(Ordering::SeqCst)), (json!(false), 1));
        assert!(shared(&d).unwrap().held().unwrap().is_empty(), "nothing of it stays");
        assert!(eyes(&d, "ab").unwrap().is_none(), "one that is not here looks at nothing");
    }
}
