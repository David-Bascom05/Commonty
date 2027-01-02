//! Translating text, for every app (docs/design/translator-app.md, Translating
//! in every app). The device gives it (`of`): a text in, a language out, and
//! the translation as it is made. The model files are fetched once for all
//! apps, and one engine is in memory (`one`), which the Translate app's talks
//! use too. Words are held only here, in the sitting, and a lock wipes them;
//! none is written or logged
#[cfg(target_os = "linux")]
mod computer;
pub mod files;
pub mod one;
mod host;
pub mod typed;

use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_translate::tongues::TONGUES;
use commonty_translate::{guess, Engine, Error, Lang, Tongue};
use files::{Download, Manifest};
use one::{Fresh, One};
pub use host::pack;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use typed::Typed;

/// The most characters of one text
pub const MOST: usize = 50_000;
/// The most texts a window has open at once; the oldest goes for one more
const OPEN: usize = 8;
/// The engine's memory is given back when nothing was asked for so long
pub const IDLE: Duration = Duration::from_secs(300);

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The other language of a talk
pub fn other(lang: Lang) -> Lang {
    match lang {
        Lang::En => Lang::Zh,
        Lang::Zh => Lang::En,
    }
}

/// The pieces of `typed`, one after another, until none is left: the one way
/// a written text is translated, the Translate app's and every other's.
/// `engine` gives the engine; `broke`: it took its models with it
pub fn work(typed: &Mutex<Typed>, engine: &dyn Fn() -> Result<Arc<Engine>, String>, broke: &dyn Fn()) {
    loop {
        let Some(next) = lock(typed).next() else { break };
        let made = engine().and_then(|engine| {
            engine.write_from(next.from, next.to, &next.text, &mut |made| lock(typed).drafted(next.of, made)).map_err(|e| {
                // the next one reads the models again; a talk that began has them
                if e != Error::Busy {
                    broke();
                }
                e.to_string()
            })
        });
        match made {
            Ok(made) => lock(typed).made(&next, made),
            Err(e) => lock(typed).failed(next.of, e),
        }
    }
}

/// What the device does for it
pub trait Host: Send + Sync {
    /// On a network that counts what it carries
    fn metered(&self) -> bool;
    /// Work behind the window, begun only while unlocked. Whether it began
    fn behind(&self, work: Box<dyn FnOnce() + Send>) -> bool;
    /// The language the person reads, as they set it (`Tongue::code`)
    fn language(&self) -> String;
    /// Bytes free where the files go, if it says
    fn free(&self) -> Option<u64>;
}

pub type Load = Box<dyn Fn(&Path) -> Result<Fresh, Error> + Send + Sync>;

/// What this device translates with
pub struct Pack {
    /// what is fetched
    pub manifest: Manifest,
    pub load: Load,
    /// the file the engine reads, where that is made of the one fetched
    pub made: Option<Made>,
}

pub struct Made {
    pub file: commonty_translate::pack::File,
    pub make: fn(&Path, &Path) -> Result<(), Error>,
}

impl Made {
    fn list(&self) -> Manifest {
        Manifest { address: String::new(), files: vec![self.file.clone()] }
    }
}

impl Pack {
    /// Whether it can be read now
    fn ready(&self, dir: &Path) -> bool {
        self.made.as_ref().map_or_else(|| self.manifest.ready(dir), |m| m.list().ready(dir))
    }

    /// Bytes fetched
    fn here(&self, dir: &Path) -> u64 {
        if self.ready(dir) { self.manifest.size() } else { self.manifest.here(dir) }
    }

    /// Bytes it still asks for on the disk
    fn room(&self, dir: &Path) -> u64 {
        let made = self.made.as_ref().filter(|_| !self.ready(dir)).map_or(0, |m| m.file.size);
        self.manifest.size() - self.here(dir) + made
    }

    /// What was fetched is here: the engine's file is made of it and held to
    /// its own hash, as if it had been fetched, and the other goes
    fn finish(&self, dir: &Path) -> Result<(), String> {
        let (Some(made), Some(from)) = (&self.made, self.manifest.files.first()) else { return Ok(()) };
        if self.ready(dir) {
            return Ok(());
        }
        let (from, new) = (dir.join(&from.name), dir.join(format!("{}.part", made.file.name)));
        let done = (made.make)(&from, &new).and_then(|()| made.file.check(&new)).map_err(|e| e.to_string());
        if let Err(e) = done.and_then(|()| std::fs::rename(&new, dir.join(&made.file.name)).map_err(|e| e.to_string())) {
            let _ = std::fs::remove_file(&new);
            return Err(e);
        }
        std::fs::remove_file(&from).map_err(|e| e.to_string())
    }

    fn remove(&self, dir: &Path) -> Result<(), String> {
        self.manifest.remove(dir)?;
        self.made.as_ref().map_or(Ok(()), |m| m.list().remove(dir))
    }
}

/// One text a window asked for
struct Asked {
    typed: Mutex<Typed>,
    lines: bool,
}

/// One sitting's (`of`): a lock drops it, words and all
pub struct Translation {
    dir: PathBuf,
    /// none: this device is too small for any
    pack: Option<Pack>,
    host: Box<dyn Host>,
    one: Arc<One>,
    download: Arc<Download>,
    asked: Mutex<BTreeMap<u64, Arc<Asked>>>,
    next: AtomicU64,
    /// mobile data may be used for the files, until the lock
    mobile: AtomicBool,
    uses: AtomicU64,
    idle: Duration,
    over: AtomicBool,
}

impl Translation {
    /// `dir` holds, in `models`, the model files
    pub fn new(dir: PathBuf, pack: Option<Pack>, host: Box<dyn Host>, idle: Duration) -> Translation {
        Translation {
            dir,
            pack,
            host,
            one: Arc::default(),
            download: Arc::default(),
            asked: Mutex::default(),
            next: AtomicU64::new(1),
            mobile: AtomicBool::new(false),
            uses: AtomicU64::new(0),
            idle,
            over: AtomicBool::new(false),
        }
    }

    /// The engine and the download, for the Translate app, which has the same
    /// files and is the other one to use them
    pub fn shared(&self) -> (Arc<One>, Arc<Download>) {
        (self.one.clone(), self.download.clone())
    }

    fn models(&self) -> PathBuf {
        self.dir.join("models")
    }

    /// Whether this device translates at all
    pub fn can(&self) -> bool {
        self.pack.is_some()
    }

    /// Whether the files are here
    pub fn ready(&self) -> bool {
        self.pack.as_ref().is_some_and(|p| p.ready(&self.models()))
    }

    fn stands(&self) -> Result<(), String> {
        if self.over.load(Ordering::SeqCst) { Err("locked".into()) } else { Ok(()) }
    }

    fn engine(&self) -> Result<Arc<Engine>, String> {
        self.stands()?;
        let pack = self.pack.as_ref().ok_or(SMALL)?;
        let engine = self.one.load(false, &|| (pack.load)(&self.models()), &|work| self.host.behind(work))?;
        if let Err(e) = self.stands() {
            self.one.unload();
            return Err(e);
        }
        Ok(engine)
    }

    fn tongue(&self, code: Option<&str>) -> Result<&'static Tongue, String> {
        let code = code.filter(|c| !c.is_empty()).map_or_else(|| self.host.language(), Into::into);
        Tongue::of(&code).ok_or_else(|| "Commonty does not translate into that language.".into())
    }

    // a text taken, unless a lock came first
    fn take(&self, text: &str, to: Option<&str>, from: Option<&str>, lines: bool) -> Result<(u64, Arc<Asked>), String> {
        if !self.can() {
            return Err(SMALL.into());
        }
        if text.chars().count() > MOST {
            return Err(format!("At most {MOST} characters at a time."));
        }
        let to = self.tongue(to)?;
        let from = from.filter(|c| !c.is_empty()).map(|c| Tongue::of(c).ok_or("not a language")).transpose()?;
        let asked = Arc::new(Asked { typed: Mutex::default(), lines });
        let mut all = lock(&self.asked);
        // under the lock that wipes them all
        self.stands()?;
        lock(&asked.typed).ask(text, to, from);
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        all.insert(id, asked.clone());
        Ok((id, asked))
    }

    fn drop_one(&self, id: u64) {
        if let Some(a) = lock(&self.asked).remove(&id) {
            lock(&a.typed).clear();
        }
    }

    fn translated(&self, asked: &Asked) {
        self.uses.fetch_add(1, Ordering::SeqCst);
        work(&asked.typed, &|| self.engine(), &|| self.one.unload());
    }

    // the memory given back once nobody asked for a while. A talk's engine is
    // the Translate app's to give back
    fn rest(self: &Arc<Self>) {
        let (me, mine) = (self.clone(), self.uses.fetch_add(1, Ordering::SeqCst) + 1);
        self.host.behind(Box::new(move || {
            let until = Instant::now() + me.idle;
            while Instant::now() < until {
                if me.uses.load(Ordering::SeqCst) != mine || me.over.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_secs(1).min(me.idle));
            }
            if me.uses.load(Ordering::SeqCst) == mine && me.one.engine().is_some_and(|e| !e.hears()) {
                me.one.unload();
            }
        }));
    }

    /// `text` in the person's own language, or in `to`, on this thread. `from`
    /// is found by itself unless given. `told` is given the translation so far
    /// and answers whether the rest is wanted. The files are not fetched for it:
    /// that is the person's to begin, in the app
    pub fn translate(self: &Arc<Self>, text: &str, to: Option<&str>, from: Option<&str>, told: &mut dyn FnMut(&str) -> bool) -> Result<String, String> {
        self.now(text, to, from, told).map(|t| lock(&t.typed).said().0)
    }

    /// `translate` for a list of lines, such as a picture's text: as many come
    /// back, each the translation of the one in its place
    pub fn lines(self: &Arc<Self>, lines: &[String], to: Option<&str>, from: Option<&str>) -> Result<Vec<String>, String> {
        if lines.is_empty() {
            return Ok(Vec::new());
        }
        self.now(&joined(lines), to, from, &mut |_| true).map(|t| lock(&t.typed).lines())
    }

    fn now(self: &Arc<Self>, text: &str, to: Option<&str>, from: Option<&str>, told: &mut dyn FnMut(&str) -> bool) -> Result<Done, String> {
        if self.can() && !self.ready() {
            return Err("The translation files are not on this device yet. Press Translate in the app once.".into());
        }
        let (id, asked) = self.take(text, to, from, false)?;
        let done = Done { of: self.clone(), id, asked: asked.clone() };
        let mut before = String::new();
        // a thread of its own translates; this one tells how far it is
        let (me, mine) = (self.clone(), asked.clone());
        if !self.host.behind(Box::new(move || me.translated(&mine))) {
            return Err("locked".into());
        }
        loop {
            let (so_far, working, error) = {
                let t = lock(&asked.typed);
                let (said, draft) = t.said();
                (if draft.is_empty() { said } else { format!("{said}{draft}") }, t.working, t.error.clone())
            };
            self.stands()?;
            if let Some(e) = error {
                return Err(e);
            }
            if so_far != before && !told(&so_far) {
                return Err("stopped".into());
            }
            if !working {
                break;
            }
            before = so_far;
            std::thread::sleep(Duration::from_millis(20));
        }
        self.rest();
        Ok(done)
    }

    // the files fetched, by this thread or the one already at it, until they
    // are here; false: they are not wanted any more, or cannot be had
    fn fetched(&self, asked: &Asked) -> bool {
        let Some(pack) = &self.pack else { return false };
        let dir = self.models();
        loop {
            if pack.ready(&dir) {
                return true;
            }
            if self.over.load(Ordering::SeqCst) || lock(&asked.typed).text().is_empty() {
                return false;
            }
            if self.download.running.swap(true, Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            self.download.cancel.store(self.over.load(Ordering::SeqCst), Ordering::SeqCst);
            *lock(&self.download.problem) = None;
            self.download.run(&pack.manifest, &dir, &|| !self.mobile.load(Ordering::SeqCst) && self.host.metered());
            let cancelled = self.download.cancel.load(Ordering::SeqCst);
            let mut problem = lock(&self.download.problem).take();
            if !cancelled && pack.manifest.ready(&dir) {
                problem = pack.finish(&dir).err();
            }
            self.download.running.store(false, Ordering::SeqCst);
            if pack.ready(&dir) {
                return true;
            }
            if !cancelled {
                let mut t = lock(&asked.typed);
                let of = t.of();
                t.failed(of, problem.unwrap_or_else(|| "The download stopped.".into()));
            }
            return false;
        }
    }

    // the window's: begun behind it, and looked at by `more`
    fn ask(self: &Arc<Self>, action: &Value) -> Result<Value, String> {
        let lines: Option<Vec<String>> = match &action["lines"] {
            Value::Null => None,
            l => Some(serde_json::from_value(l.clone()).map_err(|_| "not lines")?),
        };
        let text = match &lines {
            Some(l) => joined(l),
            None => action["text"].as_str().ok_or("no text")?.to_string(),
        };
        let text = zeroize::Zeroizing::new(text);
        if let (Some(pack), Some(free)) = (&self.pack, self.host.free()) {
            let rest = pack.room(&self.models());
            if rest > 0 && free < rest + SPARE {
                return Err(format!("Translating needs {:.1} GB more free space.", ((rest + SPARE - free) as f64 / 1e9).max(0.1)));
            }
        }
        let (id, asked) = self.take(&text, action["to"].as_str(), action["from"].as_str(), lines.is_some())?;
        let oldest: Vec<u64> = {
            let all = lock(&self.asked);
            all.keys().copied().take(all.len().saturating_sub(OPEN)).collect()
        };
        oldest.into_iter().for_each(|id| self.drop_one(id));
        let (me, mine) = (self.clone(), asked.clone());
        if !self.host.behind(Box::new(move || {
            if me.fetched(&mine) {
                me.translated(&mine);
            }
            lock(&mine.typed).working = false;
            me.rest();
        })) {
            self.drop_one(id);
            return Err("locked".into());
        }
        Ok(self.seen(id, &asked, 0))
    }

    fn files(&self) -> Value {
        let Some(pack) = &self.pack else { return Value::Null };
        let dir = self.models();
        json!({
            "size": pack.manifest.size(),
            "here": pack.here(&dir),
            "ready": pack.ready(&dir),
            "downloading": self.download.running.load(Ordering::SeqCst),
            "metered": !self.mobile.load(Ordering::SeqCst) && self.host.metered(),
            "waits": *lock(&self.download.problem),
        })
    }

    // `at`: the lines from there on, the ones before it being known
    fn seen(&self, id: u64, asked: &Asked, at: usize) -> Value {
        let t = lock(&asked.typed);
        let (said, draft) = t.said();
        let from = t.from().or_else(|| guess(t.text()));
        let same = t.from().is_none() && from.is_some() && from == t.to();
        json!({
            "id": id,
            "from": from.map(|t| t.code),
            "to": t.to().map(|t| t.code),
            // it is in that language already, as far as can be told
            "same": same,
            "said": (!asked.lines).then_some(said),
            "draft": (!asked.lines).then_some(draft),
            "at": at,
            "lines": asked.lines.then(|| t.lines().into_iter().skip(at).collect::<Vec<_>>()),
            "working": t.working,
            "error": t.error,
            "files": if self.ready() { Value::Null } else { self.files() },
        })
    }

    /// The window's `translation` command (kit/translate.js)
    pub fn handle(self: &Arc<Self>, action: &Value) -> Result<Value, String> {
        let id = action["id"].as_u64().unwrap_or(0);
        match action["do"].as_str().unwrap_or_default() {
            "able" => Ok(json!({
                "can": self.can(),
                "to": self.tongue(None).map(|t| t.code).unwrap_or("en"),
                "tongues": TONGUES.iter().map(|t| [t.code, t.name, t.english]).collect::<Vec<_>>(),
                "files": self.files(),
            })),
            "ask" => self.ask(action),
            "more" => {
                let asked = lock(&self.asked).get(&id).cloned().ok_or("not asked")?;
                Ok(self.seen(id, &asked, action["at"].as_u64().unwrap_or(0) as usize))
            }
            // the translation was closed: its words go, and a download goes on
            "stop" => {
                self.drop_one(id);
                Ok(Value::Null)
            }
            // what came of the files stays, to go on from
            "cancel" => {
                self.drop_one(id);
                self.download.cancel.store(true, Ordering::SeqCst);
                Ok(Value::Null)
            }
            "mobile" => {
                self.mobile.store(true, Ordering::SeqCst);
                Ok(Value::Null)
            }
            "remove" => {
                if self.download.running.load(Ordering::SeqCst) || lock(&self.asked).values().any(|a| lock(&a.typed).working) {
                    return Err("It is in use now.".into());
                }
                if self.one.engine().is_some_and(|e| e.hears()) {
                    return Err("Close Translate first.".into());
                }
                self.one.unload();
                if let Some(pack) = &self.pack {
                    pack.remove(&self.models())?;
                }
                Ok(self.files())
            }
            _ => Err("not a translation action".into()),
        }
    }

    /// Locked: every word wiped, the engine ended, and nothing begins any more
    pub fn over(&self) {
        {
            let mut all = lock(&self.asked);
            self.over.store(true, Ordering::SeqCst);
            for a in std::mem::take(&mut *all).into_values() {
                lock(&a.typed).clear();
            }
        }
        self.download.cancel.store(true, Ordering::SeqCst);
        self.one.unload();
    }
}

const SMALL: &str = "This device has too little memory to translate.";
/// Left free beside the files: what the app saves goes there too
const SPARE: u64 = 500_000_000;

// one line each, whatever is in them
fn joined(lines: &[String]) -> String {
    lines.iter().map(|l| l.replace(['\n', '\r'], " ")).collect::<Vec<_>>().join("\n")
}

/// A text translated on the caller's thread: its words go when the caller has them
struct Done {
    of: Arc<Translation>,
    id: u64,
    asked: Arc<Asked>,
}

impl std::ops::Deref for Done {
    type Target = Asked;
    fn deref(&self) -> &Asked {
        &self.asked
    }
}

impl Drop for Done {
    fn drop(&mut self) {
        self.of.drop_one(self.id);
    }
}

pub const APP: &str = "translation";

/// In the device's memory: gone with its sitting
#[derive(Default)]
struct Mine(Option<Arc<Translation>>);

impl OfSitting for Mine {
    const APP: &'static str = APP;
}

impl Drop for Mine {
    fn drop(&mut self) {
        if let Some(t) = self.0.take() {
            t.over();
        }
    }
}

struct Translating;

impl Service for Translating {
    // nothing is held outside the device's memory
    fn forget(&self, _: &Device, _: u64) {}
}

/// Its name for the device's `behind`
pub fn register() {
    hooks::register(APP, &Translating);
}

/// This sitting's, made by `make` when it is first asked for; None once the
/// sitting is over
pub fn made(sitting: &Sitting, make: impl FnOnce() -> Arc<Translation>) -> Option<Arc<Translation>> {
    sitting.memory(|m: &mut Mine| m.0.get_or_insert_with(make).clone())
}

/// What an app is given: this device's, while it is unlocked
pub fn of(device: &Device) -> Result<Arc<Translation>, String> {
    let sitting = device.this_sitting().ok_or("locked")?;
    made(&sitting, || Arc::new(host::this_device(device))).ok_or_else(|| "locked".into())
}
