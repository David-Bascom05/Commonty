//! What reads the text in photos on this device (docs/design/photos.md, Text
//! in photos): the model of Commonty's list, fetched by its hash, in a process
//! of its own. It is used in three ways: the photo that is open (`now`), a
//! step of the one background look at pictures (`Step`), and a picture the
//! editor has (`lines`). What is read is kept by photos_words.rs. Linux first,
//! as People's model: another device shows what this one read.
use crate::photos::parts;
use crate::photos_parts::Part;
pub use crate::photos_people_look::Blind;
use crate::photos_words::{keep, picture, wanting, KEY};
use commonty_ai_reading::models::{all, Model};
use commonty_ai_reading::{Point, Text};
use commonty_ai_runtime::bring::{bring, Not};
use commonty_ai_runtime::fetch::{Fetch, Https};
use commonty_ai_runtime::list::ModelFile;
use commonty_ai_runtime::store::{self, Store};
use commonty_app_device::device::Device;
use commonty_photos_core::library::Item;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

type Id = [u8; 32];

/// Left free on the disk beside the model
const SPARE: u64 = 500_000_000;
/// How long what the system said of the network is taken as so
const NETWORK_FOR: Duration = Duration::from_secs(10);
/// The model's process ends when nobody opened a photo for so long
const IDLE: Duration = Duration::from_secs(60);
/// So many photos are kept at once: a stop loses no more
const KEEP: usize = 64;

/// What reads a picture: the model's process, or a test's stand-in. None when
/// `go_on`, which it asks all the while, said no
pub trait Reads: Send + Sync {
    fn read(&self, w: usize, h: usize, rgb: &[u8], go_on: &dyn Fn() -> bool) -> Result<Option<Text>, Blind>;
    /// Its memory is the computer's again. Asked once more, it is back
    fn rest(&self) {}
}

/// While the library is open
#[derive(Default)]
pub(crate) struct Reader {
    by: Mutex<Option<Arc<dyn Reads>>>,
    /// counts the photos that were opened: one that was left is read no further
    opened: AtomicU64,
    /// how many that are open wait to be read: the background gives way
    waiting: AtomicUsize,
    resting: AtomicBool,
    /// held for reading while a picture is read: its process is not ended for being idle
    busy: RwLock<()>,
    getting: AtomicBool,
    /// raised by the lock and the switch: a download since an older count ends
    turn: AtomicU64,
}

impl Reader {
    fn by(&self) -> std::sync::MutexGuard<'_, Option<Arc<dyn Reads>>> { self.by.lock().unwrap_or_else(PoisonError::into_inner) }
    fn end(&self) {
        self.turn.fetch_add(1, Ordering::SeqCst);
        self.opened.fetch_add(1, Ordering::SeqCst);
        if let Some(b) = self.by().take() { b.rest(); }
    }
    #[cfg(test)]
    pub fn stand_in(&self, r: Arc<dyn Reads>) { *self.by() = Some(r); }
}

impl Part for Reader {
    // a picture may be in that process
    fn locked(&self) { self.end(); }
    // (never given one of Hidden's)
    fn hidden_closed(&self) {}
    #[cfg(test)]
    fn holds(&self, _: &Id) -> bool { false }
}

fn store(d: &Device) -> Result<Store, String> { Store::new(&d.dir.join("models")).map_err(|e| e.to_string()) }
fn used() -> Result<Model, String> { all().into_iter().next().ok_or_else(|| "there is no model".into()) }
fn files(m: &Model) -> Vec<ModelFile> { m.files().into_iter().cloned().collect() }

/// What reads, ready; none while it is not on this device, and then it is being fetched
fn ready(device: &Device) -> Result<Option<Arc<dyn Reads>>, String> {
    let r = parts(device)?.of::<Reader>();
    let mut by = r.by();
    if by.is_none() {
        let (s, m) = (store(device)?, used()?);
        if files(&m).iter().any(|f| s.path(f).is_none()) { drop(by); get(device)?; return Ok(None); }
        let sitting = device.this_sitting().ok_or("locked")?;
        *by = process::open(&s, &m, sitting)?;
    }
    Ok(by.clone())
}

/// The files still to come are fetched behind the window; asked for again, it goes on from what came
fn get(device: &Device) -> Result<(), String> {
    if !process::HERE { return Ok(()); }
    get_from(device, || Box::new(Https::default()), commonty_app_device::metered::metered)
}

fn get_from(device: &Device, source: fn() -> Box<dyn Fetch>, metered: fn() -> bool) -> Result<(), String> {
    let at = parts(device)?.of::<Reader>();
    if at.getting.swap(true, Ordering::SeqCst) { return Ok(()); }
    let mine = at.clone();
    let turn = at.turn.load(Ordering::SeqCst);
    let began = device.behind("photos", move |s| {
        let network = Mutex::new((Instant::now(), metered()));
        let costs = || {
            let mut n = network.lock().unwrap_or_else(PoisonError::into_inner);
            if n.0.elapsed() > NETWORK_FOR { *n = (Instant::now(), metered()); }
            n.1
        };
        let go = || s.now() && mine.turn.load(Ordering::SeqCst) == turn && !costs();
        let done = fetch(s.device(), &*source(), &go);
        mine.getting.store(false, Ordering::SeqCst);
        if let Err(Not::Failed(e)) = done { eprintln!("photos: the model that reads text is not here: {e}"); }
    });
    if !began { at.getting.store(false, Ordering::SeqCst); return Err("locked".into()); }
    Ok(())
}

fn fetch(device: &Device, source: &dyn Fetch, go: &(dyn Fn() -> bool + Sync)) -> Result<(), Not> {
    let other = |e: String| Not::Failed(store::Error::Io(std::io::Error::other(e)));
    let (s, files) = (store(device).map_err(other)?, files(&used().map_err(other)?));
    let more = commonty_ai_runtime::bring::lacking(&s, &files);
    if more > 0 && commonty_storage::boxes::disk_space(s.dir()).is_ok_and(|(free, _)| free < more + SPARE) { return Err(other("there is too little free space".into())); }
    bring(&s, &files, source, go, &mut |_| ())
}

/// Whether the model is on its way: who waits for a text may ask again
pub(crate) fn getting(device: &Device) -> bool { parts(device).is_ok_and(|p| p.of::<Reader>().getting.load(Ordering::SeqCst)) }

/// The switch is off: nothing reads, and what was fetched goes
pub(crate) fn forget(device: &Device) -> Result<(), String> {
    parts(device)?.of::<Reader>().end();
    let s = store(device)?;
    for f in all().iter().flat_map(files) { s.remove(&f.sha256).map_err(|e| e.to_string())?; }
    Ok(())
}

/// Text's step of the background look at the library, in the form People's
/// has: the runner says when, and gives each photo's picture once to all steps
pub struct Step {
    /// the hash its text is kept under
    pub model: String,
    by: Arc<dyn Reads>,
    at: Arc<Reader>,
    turn: u64,
    made: Vec<(Item, Text)>,
}

impl Step {
    /// None: switched off, or the model is not here yet, and then it is being fetched
    pub fn begin(device: &Device) -> Result<Option<Step>, String> {
        if !crate::photos_switches::on(device, KEY) { return Ok(None); }
        let (model, at) = (used()?.hash().to_string(), parts(device)?.of::<Reader>());
        let turn = at.turn.load(Ordering::SeqCst);
        Ok(ready(device)?.map(|by| Step { model, by, at, turn, made: Vec::new() }))
    }

    /// The photos it has not read, the newest first. Never one that is hidden or in Trash, and no video
    pub fn wants(&self, device: &Device) -> Result<Vec<Id>, String> {
        let mut all = wanting(device, &self.model)?;
        all.retain(|i| !self.made.iter().any(|(m, _)| m.id == *i));
        Ok(all)
    }

    /// One photo's screen picture, with its edits; `item`: the photo as it was
    /// when that was taken (photos_words.rs, `picture`, gives both). False when
    /// it gave way, to `go_on` or to a photo that is open: it is read another
    /// time. One that cannot be read is done too: it is not tried for ever
    pub fn look(&mut self, device: &Device, item: Item, w: usize, h: usize, rgb: &[u8], go_on: &dyn Fn() -> bool) -> Result<bool, String> {
        let at = self.at.clone();
        self.take(device, item, w, h, rgb, &|| go_on() && at.waiting.load(Ordering::SeqCst) == 0)
    }

    fn take(&mut self, device: &Device, item: Item, w: usize, h: usize, rgb: &[u8], go_on: &dyn Fn() -> bool) -> Result<bool, String> {
        let read = { let _busy = self.at.busy.read().unwrap_or_else(PoisonError::into_inner); self.by.read(w, h, rgb, go_on) };
        let done = match read {
            Ok(None) => return Ok(false),
            Err(Blind::Gone(e)) => return Err(e),
            // ended meanwhile, by the switch: no fault of the photo
            Err(Blind::Photo(e)) if self.at.turn.load(Ordering::SeqCst) != self.turn => return Err(e),
            Ok(Some(text)) => { self.made.push((item, text)); Ok(true) }
            Err(Blind::Photo(e)) => { self.made.push((item, Text::default())); Err(e) }
        };
        if self.made.len() >= KEEP { self.keep(device)?; }
        done
    }

    /// What was read goes to storage. Called too when the runner stops or gives way
    pub fn keep(&mut self, device: &Device) -> Result<(), String> {
        if self.made.is_empty() { return Ok(()); }
        keep(device, &self.model, &self.made)?;
        self.made.clear();
        Ok(())
    }
}

// one more waits, until it goes
struct Waits<'a>(&'a AtomicUsize);
impl Drop for Waits<'_> { fn drop(&mut self) { self.0.fetch_sub(1, Ordering::SeqCst); } }

/// The photo that is open, read now: true when it was. Another one opened
/// meanwhile, the switch or a lock ends it
pub(crate) fn now(device: &Device, id: &Id) -> Result<bool, String> {
    let r = parts(device)?.of::<Reader>();
    let turn = r.opened.fetch_add(1, Ordering::SeqCst) + 1;
    r.waiting.fetch_add(1, Ordering::SeqCst);
    let _waits = Waits(&r.waiting);
    let sitting = device.this_sitting().ok_or("locked")?;
    let go_on = || sitting.now() && r.opened.load(Ordering::SeqCst) == turn;
    let Some(mut step) = Step::begin(device)? else { return Ok(false) };
    let Some(p) = picture(device, id)? else { return Ok(false) };
    if !go_on() { return Ok(false); }
    let read = step.take(device, p.item, p.width as usize, p.height as usize, &p.rgb, &go_on);
    step.keep(device)?;
    rest(device, &r);
    read
}

/// Nobody opens photos any more: the model's process ends
fn rest(device: &Device, r: &Arc<Reader>) {
    if r.resting.swap(true, Ordering::SeqCst) { return; }
    let mine = r.clone();
    let began = device.behind("photos", move |s| {
        let (mut seen, mut since) = (mine.opened.load(Ordering::SeqCst), Instant::now());
        while s.now() && since.elapsed() < IDLE {
            std::thread::sleep(Duration::from_millis(500));
            let now = mine.opened.load(Ordering::SeqCst);
            if now != seen || mine.busy.try_write().is_err() { (seen, since) = (now, Instant::now()); }
        }
        mine.resting.store(false, Ordering::SeqCst);
        // (the background, where it goes on, has it back with its next photo)
        if let (Ok(_idle), Some(b)) = (mine.busy.try_write(), mine.by().as_ref()) { b.rest(); }
    });
    if !began { r.resting.store(false, Ordering::SeqCst); }
}

/// The corners of each line in a picture the editor has open, read now: their
/// places in it from 0 to 1, as the lines kept have them. Nothing of it is kept
pub fn lines(device: &Device, rgb: &commonty_photos_render::RgbImage) -> Result<Vec<[Point; 4]>, String> {
    let by = ready(device)?.ok_or(if process::HERE { "What reads text is being fetched. Try again in a moment" } else { "Text is found in pictures on Linux first" })?;
    let r = parts(device)?.of::<Reader>();
    r.waiting.fetch_add(1, Ordering::SeqCst);
    let _waits = Waits(&r.waiting);
    let sitting = device.this_sitting().ok_or("locked")?;
    let _busy = r.busy.read().unwrap_or_else(PoisonError::into_inner);
    let text = by.read(rgb.width() as usize, rgb.height() as usize, rgb.as_raw(), &|| sitting.now()).map_err(|(Blind::Photo(e) | Blind::Gone(e))| e)?;
    rest(device, &r);
    Ok(text.ok_or("locked")?.lines.into_iter().map(|l| l.corners).collect())
}

#[cfg(target_os = "linux")]
mod process {
    use super::*;
    use commonty_ai_device::worker::{this_program, TextFiles, Worker};
    use commonty_app_device::sitting::Sitting;

    pub const HERE: bool = true;
    struct Process { worker: Worker, files: TextFiles, sitting: Sitting }

    impl Reads for Process {
        fn read(&self, w: usize, h: usize, rgb: &[u8], go_on: &dyn Fn() -> bool) -> Result<Option<Text>, Blind> {
            // the turn first: a lock after it ends it, whatever it is doing
            let turn = self.worker.turn();
            if !self.sitting.now() { return Err(Blind::Gone("locked".into())); }
            if !go_on() { return Ok(None); }
            turn.reader(&self.files).map_err(Blind::Gone)?;
            turn.read(w, h, rgb, go_on).map_err(|e| if self.sitting.now() { Blind::Photo(e) } else { Blind::Gone(e) })
        }
        fn rest(&self) { self.worker.end(); }
    }

    /// Only files whose bytes were checked against their hashes are opened
    pub fn open(s: &Store, m: &Model, sitting: Sitting) -> Result<Option<Arc<dyn Reads>>, String> {
        let at = |f: &ModelFile| s.checked(f).map_err(|e| e.to_string());
        Ok(Some(Arc::new(Process { worker: Worker::new(this_program()), files: TextFiles { finds: at(&m.finds)?, reads: at(&m.reads)?, letters: at(&m.letters)? }, sitting })))
    }
}
#[cfg(not(target_os = "linux"))]
mod process {
    use super::*;
    pub const HERE: bool = false;
    pub fn open(_: &Store, _: &Model, _: commonty_app_device::sitting::Sitting) -> Result<Option<Arc<dyn Reads>>, String> { Ok(None) }
}

// on the test device, which is unix-only
#[cfg(all(test, unix))]
#[path = "e2e_reader.rs"]
mod tests;
