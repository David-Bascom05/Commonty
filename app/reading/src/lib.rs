//! Reading the text in pictures, for every app (docs/design/photos-text.md).
//! The device gives it (`of`): a picture in, lines with their places out. The
//! model is the one of Commonty's list, fetched once for all apps by its hash,
//! in a process of its own that ends with a lock and when nobody asked for a
//! minute. What an open picture says comes before what is read in the
//! background (`Step` of Photos). Nothing read is kept or logged here. Linux
//! first, as the engine is built there
use base64::Engine as _;
use commonty_ai_reading::models::{all, Model};
use commonty_ai_reading::{fits::fits, Line, Text};
use commonty_ai_runtime::bring::{bring, lacking, Not};
use commonty_ai_runtime::fetch::{Fetch, Https};
use commonty_ai_runtime::list::ModelFile;
use commonty_ai_runtime::store::{self, Store};
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::sitting::{OfSitting, Sitting};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

/// Left free on the disk beside the model
const SPARE: u64 = 500_000_000;
/// How long what the system said of the network is taken as so
const NETWORK_FOR: Duration = Duration::from_secs(10);
/// The model's process ends when nobody asked for so long
pub const IDLE: Duration = Duration::from_secs(60);
/// The largest picture a window hands over, in bytes and on a side
const MOST: usize = 24 << 20;
const SIDE: u32 = 4096;

/// Why a picture was not read
#[derive(Debug)]
pub enum Blind {
    /// this one cannot be: the next may
    Picture(String),
    /// nothing reads any more (a lock, no memory for the model): it is still to be read
    Gone(String),
    /// what reads is not on this device; on one that can, it is being fetched (`getting`)
    Coming,
}

/// What reads a picture: the model's process, or a test's stand-in. None when
/// `go_on`, which it asks all the while, said no
pub trait Reads: Send + Sync {
    fn read(&self, w: usize, h: usize, rgb: &[u8], go_on: &dyn Fn() -> bool) -> Result<Option<Text>, Blind>;
    /// Its memory is the computer's again. Asked once more, it is back
    fn rest(&self) {}
}

/// One sitting's (`of`): a lock ends it, with the picture it has
pub struct Reader {
    sitting: Sitting,
    by: Mutex<Option<Arc<dyn Reads>>>,
    /// counts the pictures that were opened: one that was left is read no further
    opened: AtomicU64,
    /// how many that are open wait to be read: the background gives way
    waiting: AtomicUsize,
    resting: AtomicBool,
    /// held for reading while a picture is read: its process is not ended for being idle
    busy: RwLock<()>,
    getting: AtomicBool,
    /// raised when all of it ends: a download and a reading since an older count end
    turn: AtomicU64,
}

// one more waits, until it goes
struct Waits<'a>(&'a AtomicUsize);
impl Drop for Waits<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn used() -> Result<Model, String> {
    all().into_iter().next().ok_or_else(|| "there is no model".into())
}
fn files(m: &Model) -> Vec<ModelFile> {
    m.files().into_iter().cloned().collect()
}

/// What its text is kept under: the hash of the model that reads
pub fn model() -> Result<String, String> {
    Ok(used()?.hash().to_string())
}

impl Reader {
    fn new(sitting: Sitting) -> Reader {
        Reader {
            sitting,
            by: Mutex::default(),
            opened: AtomicU64::new(0),
            waiting: AtomicUsize::new(0),
            resting: AtomicBool::new(false),
            busy: RwLock::new(()),
            getting: AtomicBool::new(false),
            turn: AtomicU64::new(0),
        }
    }

    fn by(&self) -> MutexGuard<'_, Option<Arc<dyn Reads>>> {
        self.by.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(any(test, feature = "stand-in"))]
    pub fn stand_in(&self, r: Arc<dyn Reads>) {
        *self.by() = Some(r);
    }

    /// Whatever it reads or fetches ends. Asked again, it begins again
    pub fn end(&self) {
        self.turn.fetch_add(1, Ordering::SeqCst);
        self.opened.fetch_add(1, Ordering::SeqCst);
        if let Some(b) = self.by().take() {
            b.rest();
        }
    }

    /// Nobody wants it read: what was fetched goes too, until it is asked for again
    pub fn forget(&self) -> Result<(), String> {
        self.end();
        let s = self.store()?;
        for f in all().iter().flat_map(files) {
            s.remove(&f.sha256).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn store(&self) -> Result<Store, String> {
        Store::new(&self.sitting.device().dir.join("models")).map_err(|e| e.to_string())
    }

    /// Whether the model is on its way: who waits for a text may ask again
    pub fn getting(&self) -> bool {
        self.getting.load(Ordering::SeqCst)
    }

    /// Whether it can read now. Where it could and has no model yet, that is fetched
    pub fn ready(self: &Arc<Self>) -> Result<bool, String> {
        Ok(self.reads()?.is_some())
    }

    /// Whether a picture can be read on this device now. Asking begins nothing
    pub fn here(&self) -> Result<bool, String> {
        if self.by().is_some() {
            return Ok(true);
        }
        let s = self.store()?;
        Ok(process::HERE && files(&used()?).iter().all(|f| s.path(f).is_some()))
    }

    fn reads(self: &Arc<Self>) -> Result<Option<Arc<dyn Reads>>, String> {
        if !self.sitting.now() {
            return Err("locked".into());
        }
        let mut by = self.by();
        if by.is_none() && process::HERE {
            let (s, m) = (self.store()?, used()?);
            if files(&m).iter().any(|f| s.path(f).is_none()) {
                drop(by);
                self.get(|| Box::new(Https::default()), commonty_app_device::metered::metered)?;
                return Ok(None);
            }
            *by = process::open(&s, &m, self.sitting.clone())?;
        }
        Ok(by.clone())
    }

    /// The files still to come are fetched behind the window, not while the
    /// network costs money; asked for again, it goes on from what came
    fn get(self: &Arc<Self>, source: fn() -> Box<dyn Fetch>, metered: fn() -> bool) -> Result<(), String> {
        if self.getting.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let (me, turn) = (self.clone(), self.turn.load(Ordering::SeqCst));
        let began = self.sitting.device().behind(APP, move |s| {
            let network = Mutex::new((Instant::now(), metered()));
            let costs = || {
                let mut n = network.lock().unwrap_or_else(PoisonError::into_inner);
                if n.0.elapsed() > NETWORK_FOR {
                    *n = (Instant::now(), metered());
                }
                n.1
            };
            let done = me.fetch(&*source(), &|| s.now() && me.turn.load(Ordering::SeqCst) == turn && !costs());
            me.getting.store(false, Ordering::SeqCst);
            if let Err(Not::Failed(e)) = done {
                eprintln!("reading: the model is not here: {e}");
            }
        });
        if !began {
            self.getting.store(false, Ordering::SeqCst);
            return Err("locked".into());
        }
        Ok(())
    }

    fn fetch(&self, source: &dyn Fetch, go: &(dyn Fn() -> bool + Sync)) -> Result<(), Not> {
        let other = |e: String| Not::Failed(store::Error::Io(std::io::Error::other(e)));
        let (s, files) = (self.store().map_err(other)?, files(&used().map_err(other)?));
        let more = lacking(&s, &files);
        if more > 0 && commonty_storage::boxes::disk_space(s.dir()).is_ok_and(|(free, _)| free < more + SPARE) {
            return Err(other("there is too little free space".into()));
        }
        bring(&s, &files, source, go, &mut |_| ())
    }

    fn one(self: &Arc<Self>, w: usize, h: usize, rgb: &[u8], go_on: &dyn Fn() -> bool) -> Result<Option<Text>, Blind> {
        let turn = self.turn.load(Ordering::SeqCst);
        let by = self.reads().map_err(Blind::Gone)?.ok_or(Blind::Coming)?;
        let _busy = self.busy.read().unwrap_or_else(PoisonError::into_inner);
        match by.read(w, h, rgb, go_on) {
            // ended meanwhile: no fault of the picture
            Err(Blind::Picture(e)) if self.turn.load(Ordering::SeqCst) != turn || !self.sitting.now() => Err(Blind::Gone(e)),
            read => read,
        }
    }

    /// A picture was opened: its number, for `read`. The one before is left
    pub fn opens(&self) -> u64 {
        self.opened.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// An open picture's text, before all that is read in the background. None
    /// when another was opened since `opens` gave `number`, or none is any more
    pub fn read(self: &Arc<Self>, number: u64, w: usize, h: usize, rgb: &[u8]) -> Result<Option<Text>, Blind> {
        self.first(w, h, rgb, &|| self.opened.load(Ordering::SeqCst) == number)
    }

    /// As `read`, for a picture that is asked for whatever is opened meanwhile
    pub fn first(self: &Arc<Self>, w: usize, h: usize, rgb: &[u8], go_on: &dyn Fn() -> bool) -> Result<Option<Text>, Blind> {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let _waits = Waits(&self.waiting);
        let read = self.one(w, h, rgb, &|| self.sitting.now() && go_on());
        self.rest(IDLE);
        read
    }

    /// One of many, behind the window: None when it gave way, to `go_on` or to
    /// a picture that is open. It is to be read another time
    pub fn behind(self: &Arc<Self>, w: usize, h: usize, rgb: &[u8], go_on: &dyn Fn() -> bool) -> Result<Option<Text>, Blind> {
        self.one(w, h, rgb, &|| go_on() && self.waiting.load(Ordering::SeqCst) == 0)
    }

    /// Nobody asks any more: the model's process ends
    pub fn rest(self: &Arc<Self>, idle: Duration) {
        if self.resting.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.clone();
        let began = self.sitting.device().behind(APP, move |s| {
            let (mut seen, mut since) = (me.opened.load(Ordering::SeqCst), Instant::now());
            while s.now() && since.elapsed() < idle {
                std::thread::sleep(idle.min(Duration::from_millis(500)));
                let now = me.opened.load(Ordering::SeqCst);
                if now != seen || me.busy.try_write().is_err() {
                    (seen, since) = (now, Instant::now());
                }
            }
            me.resting.store(false, Ordering::SeqCst);
            // (the background, where it goes on, has it back with its next picture)
            if let (Ok(_idle), Some(b)) = (me.busy.try_write(), me.by().as_ref()) {
                b.rest();
            }
        });
        if !began {
            self.resting.store(false, Ordering::SeqCst);
        }
    }

    /// The answer for a picture that was opened in a window: its lines, null
    /// for one that was not read. What reads is fetched only for one that was
    /// `asked` for by a press; `soon`: it is on its way, so asking again in a
    /// while may help. `picture` gives its bytes, once they are needed
    pub fn shown(self: &Arc<Self>, action: &Value, picture: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Value, String> {
        let number = self.opens();
        if action["asked"] != true && !self.here()? {
            return Ok(json!({ "lines": null }));
        }
        let rgb = drawn(picture()?)?;
        match self.read(number, rgb.width() as usize, rgb.height() as usize, rgb.as_raw()) {
            Ok(text) => Ok(json!({ "lines": text.map(|t| t.lines.iter().map(|l| line(l, false)).collect::<Vec<_>>()) })),
            Err(Blind::Coming) => Ok(json!({ "lines": null, "soon": self.getting() })),
            Err(Blind::Picture(e) | Blind::Gone(e)) => Err(e),
        }
    }

    /// The window's `reading` command, for a picture open in any app (shared/reading/open.js)
    pub fn handle(self: &Arc<Self>, action: &Value) -> Result<Value, String> {
        match action["do"].as_str().unwrap_or_default() {
            "able" => Ok(json!({ "can": process::HERE || self.by().is_some(), "here": self.here()? })),
            // `picture`: a PNG or a JPEG the window drew, in base64
            "picture" => self.shown(action, || {
                let coded = action["picture"].as_str().ok_or("no picture")?;
                if coded.len() > MOST {
                    return Err("The picture is too large".into());
                }
                base64::engine::general_purpose::STANDARD.decode(coded).map_err(|_| "not a picture".into())
            }),
            // it was closed
            "stop" => {
                self.opens();
                Ok(Value::Null)
            }
            _ => Err("not a reading action".into()),
        }
    }
}

// (a page of a PDF is drawn by the app's own viewer, and no larger than this either)
fn drawn(bytes: Vec<u8>) -> Result<image::RgbImage, String> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(SIDE), Some(SIDE));
    r.limits(limits);
    Ok(r.decode().map_err(|_| "not a picture")?.to_rgb8())
}

/// A line as a window draws it over the picture and a program is given it: its
/// text, its corners in parts of the picture, where each letter ends in parts
/// of the line, and what in it fits something. `found`: a search was for it
pub fn line(l: &Line, found: bool) -> Value {
    let fits: Vec<Value> = fits(&l.text)
        .into_iter()
        .map(|f| json!({ "kind": format!("{:?}", f.kind).to_lowercase(), "from": f.from, "to": f.to, "value": f.value, "or": f.or }))
        .collect();
    let mut v = json!({ "text": l.text, "at": l.corners, "ends": l.ends, "sure": l.sure, "fits": fits });
    if found {
        v["found"] = json!(true);
    }
    v
}

#[cfg(target_os = "linux")]
mod process {
    use super::*;
    use commonty_ai_device::worker::{this_program, TextFiles, Worker};

    pub const HERE: bool = true;
    struct Process {
        worker: Worker,
        files: TextFiles,
        sitting: Sitting,
    }

    impl Reads for Process {
        fn read(&self, w: usize, h: usize, rgb: &[u8], go_on: &dyn Fn() -> bool) -> Result<Option<Text>, Blind> {
            // the turn first: a lock after it ends it, whatever it is doing
            let turn = self.worker.turn();
            if !self.sitting.now() {
                return Err(Blind::Gone("locked".into()));
            }
            if !go_on() {
                return Ok(None);
            }
            turn.reader(&self.files).map_err(Blind::Gone)?;
            turn.read(w, h, rgb, go_on).map_err(Blind::Picture)
        }
        fn rest(&self) {
            self.worker.end();
        }
    }

    /// Only files whose bytes were checked against their hashes are opened
    pub fn open(s: &Store, m: &Model, sitting: Sitting) -> Result<Option<Arc<dyn Reads>>, String> {
        let at = |f: &ModelFile| s.checked(f).map_err(|e| e.to_string());
        let files = TextFiles { finds: at(&m.finds)?, reads: at(&m.reads)?, letters: at(&m.letters)? };
        Ok(Some(Arc::new(Process { worker: Worker::new(this_program()), files, sitting })))
    }
}
#[cfg(not(target_os = "linux"))]
mod process {
    use super::*;
    pub const HERE: bool = false;
    pub fn open(_: &Store, _: &Model, _: Sitting) -> Result<Option<Arc<dyn Reads>>, String> {
        Ok(None)
    }
}

pub const APP: &str = "reading";

/// In the device's memory: gone with its sitting
#[derive(Default)]
struct Mine(Option<Arc<Reader>>);
impl OfSitting for Mine {
    const APP: &'static str = APP;
}
impl Drop for Mine {
    fn drop(&mut self) {
        if let Some(r) = self.0.take() {
            r.end();
        }
    }
}

struct Reading;
impl Service for Reading {
    // nothing is held outside the device's memory
    fn forget(&self, _: &Device, _: u64) {}
}

/// Its name for the device's `behind`
pub fn register() {
    hooks::register(APP, &Reading);
}

/// What an app is given: this device's, while it is unlocked
pub fn of(device: &Device) -> Result<Arc<Reader>, String> {
    let sitting = device.this_sitting().ok_or("locked")?;
    let mine = sitting.clone();
    sitting.memory(|m: &mut Mine| m.0.get_or_insert_with(|| Arc::new(Reader::new(mine))).clone()).ok_or_else(|| "locked".into())
}

// on the test device, which is unix-only
#[cfg(all(test, unix))]
#[path = "e2e.rs"]
mod tests;
