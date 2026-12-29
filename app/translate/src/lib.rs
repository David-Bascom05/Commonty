//! The app's live translator (docs/design/translator.md, The screen): the
//! window's `translate` command on this device. Sound goes from the
//! microphone to the engine (core/translate) and nowhere else; the words are
//! kept in memory for the screen, spoken if the person asked, gone on a lock,
//! and written only when the person saves them
#[cfg(target_os = "android")]
mod mic;
#[cfg(target_os = "android")]
mod selftest;
pub mod models;
pub mod careful;
mod holding;
pub mod talk;
mod numbers;
mod typed;
mod unsaid;
pub mod voice;

use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_storage::kept;
use commonty_translate::tongues::TONGUES;
use commonty_translate::{Engine, Error, Event, Lang, Talk, Tongue};
use models::{Fetch, Manifest, Stopped};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use voice::{Out, Voice};
use zeroize::Zeroize;

/// The least memory a phone needs, as it reports it
pub const MEMORY: u64 = commonty_app_core::apps::TRANSLATE_MEMORY;

/// What the phone does for the translator
pub trait Host: Send + Sync {
    /// All the device's memory, if it says
    fn memory(&self) -> Option<u64>;
    /// The device says its memory is short
    fn short(&self) -> bool {
        false
    }
    /// What the battery has left, in percent; None on a charger, or if the
    /// device doesn't say
    fn battery(&self) -> Option<u8> {
        None
    }
    /// On a network that counts what it carries
    fn metered(&self) -> bool;
    /// The person picks a folder, and the listed files it holds are copied
    /// into `into` as `<name>.picked`. False: they picked none
    fn pick(&self, into: &Path, files: &[commonty_translate::pack::File]) -> Result<bool, String>;
    /// Whether the microphone may be used, asking the person the first time
    fn mic_ask(&self) -> Result<(), String>;
    /// The phone's page where a person allows what they refused
    fn mic_settings(&self);
    /// The microphone opened; its sound then goes to `Translate::hear`. `echo`: the phone will speak, so its own
    /// voice is to be taken out of what it hears. Opened already, it is only
    /// set to that. `talk`: said again with what the phone tells of this
    /// microphone (`Translate::mic_lost`, `held`)
    fn mic_start(&self, echo: bool, talk: u64) -> Result<(), String>;
    fn mic_stop(&self);
    fn voice(&self) -> &dyn Voice;
    /// Work behind the window, begun only while unlocked (the device's
    /// `behind`). Whether it began
    fn behind(&self, work: Box<dyn FnOnce() + Send>) -> bool;
    /// The app is being used: the idle time before a lock starts again. Only
    /// counts while the app is on the screen (the device's `activity`)
    fn used(&self);
    /// A talk in which nobody speaks for so long ends
    fn patience(&self) -> Duration {
        Duration::from_secs(300)
    }
}

/// Reads the models in a folder, which takes seconds
pub type Load = Box<dyn Fn(&Path) -> Result<Engine, Error> + Send + Sync>;

/// What the person chose, kept on this device
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Choices {
    pub yours: Lang,
    pub listen_only: bool,
    pub text_size: u8,
    pub mobile_data: bool,
    /// the first-run line was seen
    pub told: bool,
    /// translations are spoken too
    pub speak: bool,
    /// without earbuds, theirs may be spoken on the phone's speaker
    pub own_speaker: bool,
    /// the voice may go up to `voice::FASTEST` in ordinary talk too
    pub faster: bool,
    /// the two sit side by side: the other person's half is not turned round
    pub beside: bool,
    /// the language picked for typed text (`Tongue::code`); empty: the other
    /// one of the two
    pub into: String,
}

impl Default for Choices {
    fn default() -> Self {
        Choices { yours: Lang::En, listen_only: false, text_size: 1, mobile_data: false, told: false, speak: false, own_speaker: false, faster: false, beside: false, into: String::new() }
    }
}

/// Text sizes on offer, smallest first
pub const TEXT_SIZES: u8 = 4;

#[derive(Default)]
struct Download {
    running: AtomicBool,
    /// picked files being copied in and checked
    adding: AtomicBool,
    cancel: AtomicBool,
    got: AtomicU64,
    /// what was here when it began to wait for the network
    stuck: AtomicU64,
    problem: Mutex<Option<String>>,
}

impl Download {
    // a while later the network is tried again; false once it was cancelled
    fn again(&self) -> bool {
        let end = Instant::now() + AGAIN;
        while Instant::now() < end {
            if self.cancel.load(Ordering::SeqCst) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        !self.cancel.load(Ordering::SeqCst)
    }
}

/// How long nothing is typed before a translation is put back
const STILL: Duration = Duration::from_millis(800);

/// How long a download waits before it looks for the network again
const AGAIN: Duration = Duration::from_secs(3);

/// The engine with its models read. Work behind the window holds it too, until
/// `_wanted` goes: that gives the memory back, and whoever lets go of the
/// engine waits for nothing
struct Loaded {
    engine: Arc<Engine>,
    _wanted: Sender<()>,
}

/// One sitting's translator (`of`): a lock drops it, words and all
pub struct Translate {
    dir: PathBuf,
    manifest: Manifest,
    host: Box<dyn Host>,
    load: Load,
    /// kept after a stop, so the next start does not wait; given back when
    /// the screen is left, and on a lock
    engine: Mutex<Option<Loaded>>,
    /// ends when the running talk's events are all in `talk`
    drained: Mutex<Option<Receiver<()>>>,
    /// one start at a time
    starting: Mutex<()>,
    /// the models are read once, whoever asks first; the others wait
    loading: Mutex<()>,
    /// they are being read before anybody needs them
    warming: AtomicBool,
    /// held by a stop until the microphone is closed and the engine let go:
    /// `running` is false before that. A start only waits for it, and never
    /// holds it, so a lock waits for no start
    stopping: Mutex<()>,
    talk: Mutex<talk::Talk>,
    speech: Mutex<voice::Queue>,
    /// translations with a doubt in them, until its sign was seen
    holding: Mutex<holding::Holding>,
    typed: Mutex<typed::Typed>,
    /// the screen was left while typed text was being translated: the engine
    /// is given back when that ends
    left: AtomicBool,
    running: AtomicBool,
    /// moved on by every stop: a start overtaken by one gives up
    epoch: AtomicU64,
    /// its sitting is over: nothing starts any more
    over: AtomicBool,
    /// the microphone was refused at the last start
    refused: AtomicBool,
    /// the phone gives the microphone's sound to a call or another app
    held: AtomicBool,
    /// the voice comes out of the phone's own speaker: nobody is heard meanwhile
    speaking: AtomicBool,
    /// how many lines typed into the talk are being translated
    telling: AtomicUsize,
    download: Arc<Download>,
    /// when the running talk last counted as use
    used: Mutex<Option<std::time::Instant>>,
}

// how often a running talk counts as use: well under the shortest idle time
const USE: std::time::Duration = std::time::Duration::from_secs(10);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Translate {
    /// `dir` holds the choices and, in `models`, the model files
    pub fn new(dir: PathBuf, manifest: Manifest, load: Load, host: Box<dyn Host>) -> Translate {
        Translate {
            dir,
            manifest,
            host,
            load,
            engine: Mutex::default(),
            drained: Mutex::default(),
            starting: Mutex::default(),
            loading: Mutex::default(),
            warming: AtomicBool::new(false),
            stopping: Mutex::default(),
            talk: Mutex::default(),
            speech: Mutex::default(),
            holding: Default::default(),
            typed: Mutex::default(),
            left: AtomicBool::new(false),
            running: AtomicBool::new(false),
            used: Mutex::new(None),
            epoch: AtomicU64::new(0),
            over: AtomicBool::new(false),
            refused: AtomicBool::new(false),
            held: AtomicBool::new(false),
            speaking: AtomicBool::new(false),
            telling: AtomicUsize::new(0),
            download: Arc::default(),
        }
    }

    fn models(&self) -> PathBuf {
        self.dir.join("models")
    }

    // there while a download is wanted and not over
    fn unfinished(&self) -> PathBuf {
        self.models().join(".unfinished")
    }

    // the choices kept: the first ones where there are none, an error where
    // the file cannot be read now, so that it is not written over
    fn chosen(&self) -> Result<Choices, String> {
        let kept = kept::read(&self.dir.join("choices.json")).map_err(|e| format!("Your choices cannot be read now: {e}"))?;
        Ok(kept.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
    }

    /// What the person chose; while that cannot be read, the first choices,
    /// which speak nothing and use no mobile data
    pub fn choices(&self) -> Choices {
        self.chosen().unwrap_or_default()
    }

    fn keep(&self, c: &Choices) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        kept::write(&self.dir.join("choices.json"), &serde_json::to_vec(c).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }

    fn enough_memory(&self) -> bool {
        self.host.memory().is_none_or(|m| m >= MEMORY)
    }

    pub fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    fn engine(&self) -> Option<Arc<Engine>> {
        lock(&self.engine).as_ref().map(|l| l.engine.clone())
    }

    // the models read, which takes seconds, and kept
    fn loaded(self: &Arc<Self>) -> Result<Arc<Engine>, String> {
        let _one = lock(&self.loading);
        if let Some(engine) = self.engine() {
            return Ok(engine);
        }
        let engine = Arc::new((self.load)(&self.models()).map_err(|e| e.to_string())?);
        let (wanted, let_go) = std::sync::mpsc::channel::<()>();
        let held = engine.clone();
        let me = Arc::downgrade(self);
        if !self.host.behind(Box::new(move || {
            // while nobody is at work with them, other apps come first
            while let Err(RecvTimeoutError::Timeout) = let_go.recv_timeout(LOOK) {
                let Some(me) = me.upgrade() else { break };
                me.unload_if(|| me.host.short());
            }
            drop(held);
        })) {
            return Err("locked".into());
        }
        *lock(&self.engine) = Some(Loaded { engine: engine.clone(), _wanted: wanted });
        Ok(engine)
    }

    /// The microphone's sound, 16 kHz mono
    pub fn hear(&self, sound: &[i16]) {
        if !self.running() {
            return;
        }
        // people talking through the phone do not touch it: a talk on the
        // screen is use, and with the screen off or the app left it is not
        let due = {
            let mut used = lock(&self.used);
            let due = used.is_none_or(|at| at.elapsed() >= USE);
            if due {
                *used = Some(std::time::Instant::now());
            }
            due
        };
        if due {
            self.host.used();
        }
        if let Some(engine) = self.engine() {
            engine.feed(sound);
        }
    }

    // the phone and the files there to translate with
    fn able(&self) -> Result<(), String> {
        if !self.enough_memory() {
            return Err("This phone has too little memory to translate.".into());
        }
        if !self.manifest.ready(&self.models()) {
            return Err("Download the translation files first.".into());
        }
        Ok(())
    }

    /// The typed text as it now stands, translated behind the window
    fn write(self: &Arc<Self>, text: &str, theirs: Option<&'static Tongue>) -> Result<(), String> {
        if text.chars().count() > typed::MOST {
            return Err(format!("At most {} characters at a time.", typed::MOST));
        }
        self.able()?;
        if self.running() {
            return Err("Stop first.".into());
        }
        let begin = {
            // under its lock: a lock of the device after this wipes it
            let mut typed = lock(&self.typed);
            if self.over.load(Ordering::SeqCst) {
                return Err("locked".into());
            }
            let c = self.choices();
            typed.set(text, Tongue::of(&c.into), theirs, c.yours)
        };
        self.left.store(false, Ordering::SeqCst);
        if begin {
            let waits = Unbegun(Some(self.clone()));
            if !self.aside(move |me| {
                waits.begins();
                me.write_all();
            }) {
                return Err("locked".into());
            }
        }
        Ok(())
    }

    /// Typed during a talk, or under one that was stopped: it stands among the
    /// lines at once as typed, for the other person to read, then translated.
    /// `fixed`: a phrase of the app's own, with what it means in their language
    fn tell(self: &Arc<Self>, side: talk::Side, text: &str, fixed: Option<&str>) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(());
        }
        if text.chars().count() > TOLD {
            return Err(format!("At most {TOLD} characters at a time."));
        }
        self.able()?;
        let mut typed = typed::Typed::default();
        let number = {
            // under its lock: a lock of the device after this wipes the line
            let mut talk = lock(&self.talk);
            if self.over.load(Ordering::SeqCst) {
                return Err("locked".into());
            }
            let Some(mine) = talk.mine().filter(|_| self.running() || talk.with.is_some() || !talk.lines.is_empty()) else {
                return Err("Start first.".into());
            };
            // the other one types only where nobody listens to them
            let (to, own) = match (side, talk.with) {
                (talk::Side::Theirs, None) => return Err("not a talk they type in".into()),
                (talk::Side::Theirs, Some(_)) => (mine.into(), None),
                (talk::Side::Yours, with) => (with.unwrap_or_else(|| other(mine).into()), Some(mine)),
            };
            let number = talk.tell(side, text);
            // they can read it as it is: an address copied in their language
            if fixed.is_some() || to.has(text) {
                talk.telling(number, fixed.unwrap_or(text).into(), String::new(), None);
                return Ok(());
            }
            typed.set(text, Some(to), None, own.unwrap_or(mine));
            number
        };
        self.telling.fetch_add(1, Ordering::SeqCst);
        let telling = Telling(self.clone());
        if self.aside(move |me| {
            let telling = telling;
            me.tell_all(number, typed);
            drop(telling);
        }) {
            Ok(())
        } else {
            Err("locked".into())
        }
    }

    // a fixed phrase stands in the talk for line `of`, whose translation may be
    // wrong; where the voice is on, it says this one, and not that
    fn instead(self: &Arc<Self>, of: u64, text: &str, fixed: &str) -> Result<(), String> {
        self.tell(talk::Side::Yours, text, Some(fixed))?;
        let c = self.choices();
        let (at, theirs) = {
            let talk = lock(&self.talk);
            (talk.heard_as(of), talk.theirs())
        };
        let held = at.and_then(|line| lock(&self.holding).drop_line(line));
        if let Some(p) = held {
            lock(&self.speech).piece(p.line, &p.solid);
        }
        match theirs {
            // the words are on the screen where it cannot be said
            Some(theirs) if c.speak && self.running() => drop(self.aloud(&c, fixed.to_string().into(), theirs)),
            _ => {}
        }
        Ok(())
    }

    /// A talk begins that both type: the other one's language is `with`, which
    /// nobody listens for
    fn open(&self, with: &'static Tongue) -> Result<(), String> {
        self.able()?;
        let c = self.choices();
        let _none_starts = lock(&self.starting);
        let mut talk = lock(&self.talk);
        if self.over.load(Ordering::SeqCst) {
            return Err("locked".into());
        }
        if self.running() || !talk.lines.is_empty() {
            return Err("Close the talk first.".into());
        }
        if *with == *<&Tongue>::from(c.yours) {
            return Err("Two different languages, please.".into());
        }
        talk.open(c.yours, with);
        Ok(())
    }

    // line `number`'s pieces, while it stands
    fn tell_all(self: &Arc<Self>, number: u64, mut typed: typed::Typed) {
        while let Some(next) = typed.next() {
            let made = self.write_engine().and_then(|engine| {
                engine
                    .write(next.to, &next.text, &mut |made| {
                        typed.drafted(&next, made);
                        let (said, draft) = typed.said();
                        lock(&self.talk).telling(number, said, draft, typed.back())
                    })
                    .map_err(|e| e.to_string())
            });
            match made {
                Ok(made) => typed.made(&next, made),
                // the translation stands without it
                Err(_) if next.back => {
                    if !self.running() {
                        self.unload();
                    }
                    break;
                }
                Err(e) => {
                    let mut talk = lock(&self.talk);
                    // what was typed stands as it is; a talk that broke says so itself
                    if talk.telling(number, String::new(), String::new(), None) && !self.running() {
                        talk.error = Some(e);
                    }
                    drop(talk);
                    if !self.running() {
                        self.unload();
                    }
                    break;
                }
            }
            let (said, draft) = typed.said();
            let mut talk = lock(&self.talk);
            if !talk.telling(number, said, draft, typed.back()) {
                break;
            }
            if !typed.translating() {
                talk.doubt(number);
            }
        }
        typed.clear();
    }

    // the typed text's pieces, one after another, until none is left
    fn write_all(self: &Arc<Self>) {
        loop {
            let Some(next) = lock(&self.typed).next() else { break };
            // while somebody types, the next word is not to wait for a way back
            if next.back && !self.stands_still(&next) {
                continue;
            }
            let made = self.write_engine().and_then(|engine| {
                engine.write(next.to, &next.text, &mut |made| lock(&self.typed).drafted(&next, made)).map_err(|e| {
                    // the next one reads the models again; a talk that began has them
                    if e != Error::Busy {
                        self.unload();
                    }
                    e.to_string()
                })
            });
            match made {
                Ok(made) => lock(&self.typed).made(&next, made),
                Err(e) => lock(&self.typed).failed(&next, e),
            }
        }
        self.let_go();
    }

    // whether the typed text stays as it is for a moment
    fn stands_still(&self, next: &typed::Next) -> bool {
        let end = Instant::now() + STILL;
        while Instant::now() < end {
            if !lock(&self.typed).stands(next) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    // one load at a time, and none kept past a lock
    fn write_engine(self: &Arc<Self>) -> Result<Arc<Engine>, String> {
        let _one = lock(&self.starting);
        if self.over.load(Ordering::SeqCst) {
            return Err("locked".into());
        }
        let engine = self.loaded()?;
        if self.over.load(Ordering::SeqCst) {
            self.unload();
            return Err("locked".into());
        }
        Ok(engine)
    }

    // the engine given back, now or when the typed text in work is done
    fn rest(&self) {
        self.left.store(true, Ordering::SeqCst);
        self.let_go();
    }

    // the models' memory given back, if the screen was left and nobody is at
    // work with them; else whoever is asks this when done
    fn let_go(&self) {
        self.unload_if(|| self.left.swap(false, Ordering::SeqCst));
    }

    // held to the end, `starting` keeps a start from taking what is unloaded
    fn unload_if(&self, why: impl FnOnce() -> bool) {
        let Ok(_none_starts) = self.starting.try_lock() else { return };
        let used = self.running() || self.warming.load(Ordering::SeqCst) || lock(&self.typed).working || self.telling.load(Ordering::SeqCst) > 0;
        if !used && why() {
            self.unload();
        }
    }

    // the screen is open, and what it is for needs the models: reading them
    // takes about ten seconds, which Start or the first text then need not wait
    fn warm(self: &Arc<Self>) -> Result<(), String> {
        self.able()?;
        self.left.store(false, Ordering::SeqCst);
        if self.host.short() || self.engine().is_some() || self.warming.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        if !self.aside(|me| {
            // what fails here is said by the one who needs them
            if let Err(e) = me.loaded() {
                eprintln!("translate: not read ahead: {e}");
            }
            me.warming.store(false, Ordering::SeqCst);
            // locked, or the files deleted, while they were read
            if me.over.load(Ordering::SeqCst) || !me.manifest.ready(&me.models()) {
                me.unload();
            }
            me.let_go();
        }) {
            self.warming.store(false, Ordering::SeqCst);
        }
        Ok(())
    }

    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        self.left.store(false, Ordering::SeqCst);
        let begun = self.begin();
        // refused, or the screen left meanwhile
        self.let_go();
        begun
    }

    fn begin(self: &Arc<Self>) -> Result<(), String> {
        self.able()?;
        let _one = lock(&self.starting);
        if self.over.load(Ordering::SeqCst) {
            return Err("locked".into());
        }
        if self.running() {
            return Ok(());
        }
        if lock(&self.talk).with.is_some() {
            return Err("Close the talk first.".into());
        }
        // a stop still at work would close this talk's microphone
        drop(lock(&self.stopping));
        let mine = self.epoch.load(Ordering::SeqCst);
        // before the models are read: that takes seconds
        let asked = self.host.mic_ask();
        self.refused.store(asked.is_err(), Ordering::SeqCst);
        asked?;
        let c = self.choices();
        let engine = self.loaded()?;
        let talk = Talk { theirs: other(c.yours), mine: c.yours, listen_only: c.listen_only };
        let events = engine.start(talk, &|work| self.host.behind(work)).map_err(|e| {
            // the next start reads the models again
            self.unload();
            e.to_string()
        })?;
        // a line of the last talk, asked for again, is not to be heard in this
        self.hush();
        // a call may be on already: said as soon as it opens
        self.held.store(false, Ordering::SeqCst);
        if let Err(e) = self.host.mic_start(c.speak, mine) {
            // an engine kept from the last talk would stay in this one, and
            // refuse every later start
            engine.abandon();
            return Err(e);
        }
        let id = {
            let mut talk = lock(&self.talk);
            // a stop or a lock while the models loaded or the person was
            // asked: this engine is dropped with its talk
            if self.epoch.load(Ordering::SeqCst) != mine || self.over.load(Ordering::SeqCst) {
                drop(talk);
                engine.abandon();
                if self.over.load(Ordering::SeqCst) {
                    self.unload();
                }
                self.host.mic_stop();
                return Ok(());
            }
            talk.go_on(c.yours);
            {
                let mut speech = lock(&self.speech);
                speech.clear();
                speech.pace(c.faster);
            }
            self.running.store(true, Ordering::SeqCst);
            talk.id
        };
        let (done, drained) = std::sync::mpsc::channel();
        *lock(&self.drained) = Some(drained);
        let of = Arc::downgrade(&engine);
        if !self.aside(move |me| {
            me.drain(&events, id, mine, &of);
            drop(done);
        }) {
            self.forget();
            return Err("locked".into());
        }
        Ok(())
    }

    /// `f` on a thread of its own, while unlocked
    pub(crate) fn aside(self: &Arc<Self>, f: impl FnOnce(&Arc<Self>) + Send + 'static) -> bool {
        let me = self.clone();
        self.host.behind(Box::new(move || f(&me)))
    }

    // the events of engine `of`, put in conversation `id` and spoken
    fn drain(self: &Arc<Self>, events: &Receiver<Event>, id: u64, epoch: u64, of: &Weak<Engine>) {
        let patience = self.host.patience();
        let mut heard = Instant::now();
        let mut looked: Option<Instant> = None;
        loop {
            if looked.is_none_or(|at| at.elapsed() >= patience / 10) {
                looked = Some(Instant::now());
                if let Some(left) = self.host.battery().filter(|left| *left <= LOW) {
                    let mut talk = lock(&self.talk);
                    if talk.id == id && talk.low.is_none() {
                        talk.low = Some((left, Instant::now()));
                    }
                }
            }
            self.pass_on();
            let due = lock(&self.holding).due().map(|at| at.saturating_duration_since(Instant::now()));
            let event = match events.recv_timeout(due.map_or(patience / 10, |d| d.min(patience / 10))) {
                Ok(event) => event,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    self.pass_on();
                    self.speak();
                    if self.held.load(Ordering::SeqCst) {
                        heard = Instant::now();
                    } else if heard.elapsed() >= patience {
                        // the screen and the models would go on until the battery is empty
                        self.end_for(epoch, "Nobody spoke for 5 minutes. Press Start to go on.");
                        heard = Instant::now();
                    }
                    continue;
                }
            };
            if matches!(event, Event::Heard { .. }) {
                heard = Instant::now();
            }
            let failed = matches!(event, Event::Failed { .. });
            {
                let mut talk = lock(&self.talk);
                // cleared: these words are nobody's any more
                if talk.id != id {
                    continue;
                }
                let translated = match &event {
                    Event::Translated { line, lang, solid, after_ms, .. } => Some((*line, *lang, zeroize::Zeroizing::new(solid.clone()), *after_ms)),
                    _ => None,
                };
                let over = if let Event::Done { line } = &event { Some(*line) } else { None };
                talk.take(event);
                if let Some(line) = over {
                    lock(&self.holding).over(line, talk.doubted(line), Instant::now());
                }
                if let Some((line, lang, solid, after_ms)) = translated {
                    // the sign is up before the voice says it
                    let sure = talk.sure(line);
                    lock(&self.holding).take((line, lang, &solid, after_ms), sure, talk.doubted(line), Instant::now());
                }
            }
            self.pass_on();
            if failed {
                let _stopping = lock(&self.stopping);
                // stopped meanwhile, the next talk may be on: it goes on
                let mine = {
                    let talk = lock(&self.talk);
                    talk.id == id && self.running()
                };
                if mine && self.halt(None) {
                    self.host.mic_stop();
                }
                // it took the models with it
                lock(&self.engine).take_if(|l| std::ptr::eq(Arc::as_ptr(&l.engine), of.as_ptr()));
                if mine {
                    self.hush();
                }
            }
            self.speak();
        }
    }

    // what waited for its sign goes to the voice
    fn pass_on(&self) {
        let ready = lock(&self.holding).ready(Instant::now());
        for p in ready {
            self.queue(p.line, p.lang, &p.solid, p.after_ms);
        }
    }

    // committed words of a translation into `lang`, for whoever reads it
    fn queue(&self, line: u64, lang: Lang, solid: &str, after_ms: u64) {
        let mut speech = lock(&self.speech);
        // taken whether it is said or not: switching the voice on reads
        // nothing back
        let Some(mut text) = speech.piece(line, solid) else { return };
        let c = self.choices();
        if let Some(out) = self.out(&c, lang).filter(|_| c.speak && self.running() && !self.held.load(Ordering::SeqCst)) {
            speech.add(out, text, lang, Instant::now(), after_ms);
        } else {
            text.zeroize();
        }
    }

    // where a translation into `lang` may be heard. The person's own language
    // goes to their earbuds, the other person's to the speaker; without
    // earbuds the person's is text unless they allowed the speaker, and
    // listening only never uses it
    fn out(&self, c: &Choices, lang: Lang) -> Option<Out> {
        if self.host.voice().missing(code(lang)) {
            None
        } else if lang != c.yours {
            (!c.listen_only).then_some(Out::Speaker)
        } else if self.host.voice().earbuds() {
            Some(Out::Earbuds)
        } else {
            (c.own_speaker && !c.listen_only).then_some(Out::Speaker)
        }
    }

    // what waits is handed to the phone's voice
    fn speak(&self) {
        let ready = lock(&self.speech).ready(Instant::now());
        for mut u in ready {
            if u.again && !self.over.load(Ordering::SeqCst) {
                self.host.voice().say(&u);
            } else if self.running() {
                // the delay's parts, and no word: the voice tells its own
                eprintln!("translate: piece {}: final {} ms after the first of its sound, waited {} ms, speed {}", u.id, u.after_ms, u.waited_ms, u.speed);
                self.host.voice().say(&u);
            }
            u.text.zeroize();
        }
    }

    // the translation of line `number` said again, to the one who reads it;
    // a call or a lecture is not talked into
    fn again(&self, number: u64) -> Result<(), String> {
        let mut c = self.choices();
        let (text, lang) = {
            let talk = lock(&self.talk);
            let line = talk.lines.iter().find(|l| l.line == number).ok_or("no such line")?;
            // both type: there is no lecture to be quiet in
            c.listen_only &= talk.with.is_none();
            let lang = if line.side == Some(talk::Side::Yours) { talk.theirs() } else { None };
            (line.said.clone(), lang.unwrap_or_else(|| c.yours.into()))
        };
        let text = zeroize::Zeroizing::new(text);
        if text.trim().is_empty() {
            return Ok(());
        }
        self.aloud(&c, text, lang)
    }

    // a built-in phrase, as the person picked it: no model is needed for it
    fn phrase(&self, text: &str, lang: &'static Tongue) -> Result<(), String> {
        if text.chars().count() > PHRASE {
            return Err("too long a phrase".into());
        }
        self.aloud(&self.choices(), text.to_string().into(), lang)
    }

    // one text said slowly, for whoever reads that language
    fn aloud(&self, c: &Choices, mut text: zeroize::Zeroizing<String>, lang: &'static Tongue) -> Result<(), String> {
        let voice = self.host.voice();
        let out = if *lang == *<&Tongue>::from(c.yours) && voice.earbuds() { Out::Earbuds } else { Out::Speaker };
        if self.running() && self.held.load(Ordering::SeqCst) {
            return Err("A call or another app has the microphone.".into());
        }
        if voice.missing(lang.code) {
            return Err(format!("No offline voice for {}.", lang.name));
        }
        if c.listen_only && out == Out::Speaker {
            return Err("Put earbuds in to hear it.".into());
        }
        lock(&self.speech).again(out, std::mem::take(&mut *text), lang.code);
        self.speak();
        Ok(())
    }

    fn hush(&self) {
        lock(&self.holding).clear();
        lock(&self.speech).clear();
        self.host.voice().hush();
        self.playing(Out::Speaker, false);
    }

    /// The voice starts or stops being heard. What the phone's own speaker
    /// says is not listened to
    pub fn playing(&self, out: Out, on: bool) {
        if out == Out::Speaker {
            self.speaking.store(on, Ordering::SeqCst);
            if let Some(engine) = self.engine() {
                engine.mute(on);
            }
        }
    }

    /// Utterance `id` is over, said or not, or its last sound is on its way
    pub fn said(&self, id: u64) {
        lock(&self.speech).done(id);
        self.speak();
    }

    /// The earbuds are gone: their voice stops, and nothing of it moves to
    /// the speaker
    pub fn earbuds_gone(&self) {
        lock(&self.speech).hush(Out::Earbuds);
    }

    /// The phone gives the sound of the microphone opened for talk `of` to a
    /// call or another app, or gives it back. Nothing is said aloud meanwhile;
    /// the talk goes on after
    pub fn held(self: &Arc<Self>, of: u64, on: bool) {
        if self.epoch.load(Ordering::SeqCst) != of {
            return;
        }
        if self.held.swap(on, Ordering::SeqCst) != on && on {
            self.aside(|t| {
                if t.held.load(Ordering::SeqCst) {
                    t.hush();
                }
            });
        }
    }

    /// The microphone opened for talk `of` failed: that talk stops, or the
    /// start still at work on it, and the screen says why. A later start is
    /// left alone, also one that has not opened its own yet
    pub fn mic_lost(self: &Arc<Self>, of: u64) {
        self.end_for(of, "The microphone stopped. Press Start to go on.");
    }

    // talk `of` ended by itself, and why
    fn end_for(self: &Arc<Self>, of: u64, why: &'static str) {
        self.aside(move |t| {
            if !t.stop_of(Some(of)) {
                return;
            }
            let mut talk = lock(&t.talk);
            // started or stopped again since: nothing to say any more
            if !t.running() && t.epoch.load(Ordering::SeqCst) == of + 1 {
                talk.error = Some(why.into());
            }
        });
    }

    fn halt(&self, only: Option<u64>) -> bool {
        let _talk = lock(&self.talk);
        if only.is_some_and(|epoch| epoch != self.epoch.load(Ordering::SeqCst)) {
            return false;
        }
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.running.swap(false, Ordering::SeqCst)
    }

    /// The microphone closed, and what was not yet translated dropped, at once
    pub fn stop(&self) {
        self.stop_of(None);
    }

    /// The phone closed the microphone itself: the talk it was open for is
    /// over, or the start still at work on one. Told on the screen's thread,
    /// so the stopping is another's, which leaves a later talk alone
    pub fn closed(self: &Arc<Self>) {
        let epoch = self.epoch.load(Ordering::SeqCst);
        self.aside(move |t| {
            t.stop_of(Some(epoch));
        });
    }

    // whether it was for the talk, or the start, that is on: every stop holds
    // `stopping`, so none comes in between
    fn stop_of(&self, only: Option<u64>) -> bool {
        let _stopping = lock(&self.stopping);
        let its = only.is_none_or(|epoch| epoch == self.epoch.load(Ordering::SeqCst));
        if !self.halt(only) {
            return its;
        }
        self.host.mic_stop();
        self.hush();
        if let Some(engine) = self.engine() {
            engine.abandon();
        }
        if let Some(drained) = lock(&self.drained).take() {
            // what was sent before is put in; nothing is sent, so it returns
            // when that is done, or after a moment with a line still in work
            let _ = drained.recv_timeout(Duration::from_millis(50));
        }
        true
    }

    // the models' memory given back, without keeping anyone waiting
    fn unload(&self) {
        if let Some(loaded) = lock(&self.engine).take() {
            loaded.engine.abandon();
        }
    }

    /// The microphone closed and every word gone, at once
    fn forget(&self) {
        let _stopping = lock(&self.stopping);
        if self.halt(None) {
            self.host.mic_stop();
        }
        self.hush();
        lock(&self.talk).clear(None);
        lock(&self.typed).clear();
        self.unload();
    }

    /// Locked: `forget`, and nothing starts here again. An engine still
    /// loading is dropped by its start, which sees it. A download stops, and
    /// goes on in the next sitting
    pub fn over(&self) {
        self.over.store(true, Ordering::SeqCst);
        self.download.cancel.store(true, Ordering::SeqCst);
        self.forget();
    }

    /// The conversation as text, to save; None when there is none
    pub fn text(&self) -> Option<String> {
        let talk = lock(&self.talk);
        (!talk.lines.is_empty()).then(|| talk.text())
    }

    /// The conversation saved as text through `write`, only on the person's
    /// press: named for `when` ("2026-12-23 14.05.09", the person's own clock)
    /// and what they call it. The same talk saved again, with more in it, is the
    /// same file
    pub fn save(&self, when: &str, called: &str, write: impl FnOnce(&str, &[u8]) -> Result<(), String>) -> Result<Value, String> {
        if when.is_empty() || when.len() > 20 || !when.bytes().all(|b| b.is_ascii_digit() || b" .-".contains(&b)) {
            return Err("not a time".into());
        }
        let (id, name, mut text) = {
            let talk = lock(&self.talk);
            if talk.lines.is_empty() {
                return Err("Nothing to save.".into());
            }
            let name = talk.saved.as_ref().map(|(name, _)| name.clone());
            (talk.id, name.unwrap_or_else(|| format!("Translations/{}.txt", format!("{when} {}", file_name(called)).trim_end())), talk.text())
        };
        let written = write(&name, text.as_bytes());
        let mark = talk::mark(&text);
        text.zeroize();
        written?;
        let mut talk = lock(&self.talk);
        if talk.id == id {
            talk.saved = Some((name.clone(), mark));
        }
        Ok(json!({ "saved": name }))
    }

    fn download(self: &Arc<Self>) -> Result<(), String> {
        if !self.enough_memory() {
            return Err("This phone has too little memory to translate.".into());
        }
        if !self.manifest.published() {
            return Err("The translation files are not available yet.".into());
        }
        if self.download.running.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.download.cancel.store(self.over.load(Ordering::SeqCst), Ordering::SeqCst);
        // a lock or the app's end cuts it off: the next sitting goes on
        let _ = std::fs::create_dir_all(self.models()).and_then(|()| std::fs::write(self.unfinished(), b""));
        self.download.got.store(self.manifest.here(&self.models()), Ordering::SeqCst);
        *lock(&self.download.problem) = None;
        let began = self.aside(|me| {
            let metered = || !me.choices().mobile_data && me.host.metered();
            let dir = me.models();
            let fetch = Fetch { manifest: &me.manifest, dir: &dir, cancel: &me.download.cancel, got: &me.download.got, metered: &metered };
            loop {
                let ended = fetch.run().err();
                me.download.stuck.store(me.download.got.load(Ordering::SeqCst), Ordering::SeqCst);
                *lock(&me.download.problem) = ended.as_ref().and_then(Stopped::words);
                if !ended.is_some_and(|e| e.waits()) || !me.download.again() {
                    break;
                }
            }
            if me.download.cancel.load(Ordering::SeqCst) {
                *lock(&me.download.problem) = None;
            }
            if !me.over.load(Ordering::SeqCst) {
                let _ = std::fs::remove_file(me.unfinished());
            }
            me.download.running.store(false, Ordering::SeqCst);
        });
        if !began {
            self.download.running.store(false, Ordering::SeqCst);
            return Err("locked".into());
        }
        Ok(())
    }

    // the other way in: files the person has, checked as downloaded ones are
    fn add(self: &Arc<Self>) -> Result<(), String> {
        if !self.enough_memory() {
            return Err("This phone has too little memory to translate.".into());
        }
        if self.download.running.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.download.adding.store(true, Ordering::SeqCst);
        *lock(&self.download.problem) = None;
        let done = |me: &Translate| {
            me.download.adding.store(false, Ordering::SeqCst);
            me.download.running.store(false, Ordering::SeqCst);
        };
        let began = self.aside(move |me| {
            let dir = me.models();
            let ended = std::fs::create_dir_all(&dir)
                .map_err(|e| e.to_string())
                .and_then(|()| me.host.pick(&dir, &me.manifest.files))
                .and_then(|picked| if picked { models::take(&me.manifest, &dir) } else { Ok(()) });
            *lock(&me.download.problem) = ended.err();
            done(me);
        });
        if !began {
            done(self);
            return Err("locked".into());
        }
        Ok(())
    }

    fn delete(&self) -> Result<(), String> {
        if self.running() || self.download.running.load(Ordering::SeqCst) {
            return Err("Stop first.".into());
        }
        let gone = std::fs::remove_dir_all(self.models());
        // read ahead, they may be in memory
        self.unload();
        match gone {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }

    // the screen's view: the lines changed since what it has
    fn state(&self, has_talk: u64, has_rev: u64) -> Value {
        let c = self.choices();
        let dir = self.models();
        let downloading = self.download.running.load(Ordering::SeqCst);
        let here = if downloading { self.download.got.load(Ordering::SeqCst) } else { self.manifest.here(&dir) };
        // more came since: it waits no longer
        let moves = downloading && here != self.download.stuck.load(Ordering::SeqCst);
        let models = json!({
            "published": self.manifest.published(),
            "listed": self.manifest.listed(),
            "adding": self.download.adding.load(Ordering::SeqCst),
            "size": self.manifest.size(),
            "here": here,
            "ready": self.manifest.ready(&dir),
            "downloading": downloading,
            "problem": lock(&self.download.problem).as_ref().filter(|_| !moves),
            "enoughMemory": self.enough_memory(),
        });
        // a voice whose answers were late is looked at again while the screen asks
        self.speak();
        let voice = self.host.voice();
        let missing: Vec<Lang> = if c.speak { [c.yours, other(c.yours)].into_iter().take(if c.listen_only { 1 } else { 2 }).filter(|&l| voice.missing(code(l))).collect() } else { Vec::new() };
        let late = lock(&self.speech).late(Instant::now());
        let typed = {
            let t = lock(&self.typed);
            let (said, draft) = t.said();
            json!({ "text": t.text(), "said": said, "draft": draft, "lang": t.to().or_else(|| Tongue::of(&c.into)).unwrap_or_else(|| other(c.yours).into()).code, "tongues": TONGUES.iter().map(|t| [t.code, t.name, t.english]).collect::<Vec<_>>(), "working": t.translating(), "back": t.back(), "doubts": t.doubts(), "checking": t.working && !t.translating(), "error": t.error })
        };
        let talk = lock(&self.talk);
        let from = if has_talk == talk.id { has_rev } else { 0 };
        json!({
            "choices": c,
            "models": models,
            "running": self.running(),
            "typed": typed,
            "talk": talk.id,
            "with": talk.with.map(|t| t.code),
            "rev": talk.rev,
            "lines": talk.since(from),
            "behind": talk.behind,
            "lost": talk.lost,
            // the file it is in, and whether something is not in it
            "file": talk.saved.as_ref().map(|(name, _)| name),
            "unsaved": !self.running() && talk.unsaved(),
            "noisy": self.running() && talk.noisy,
            // for a minute, once a talk
            "battery": talk.low.filter(|(_, at)| at.elapsed() < self.host.patience() / 5).map(|(left, _)| left),
            "error": talk.error,
            "refused": self.refused.load(Ordering::SeqCst),
            "held": self.running() && self.held.load(Ordering::SeqCst),
            "speaking": self.running() && self.speaking.load(Ordering::SeqCst),
            "voice": { "can": voice.can(), "missing": missing, "behind": c.speak && self.running() && late, "earbuds": c.speak && voice.earbuds() },
        })
    }

    /// The window's `translate` command. Saving is the app's own
    /// (`text`): it goes into the person's files
    pub fn handle(self: &Arc<Self>, action: &Value) -> Result<Value, String> {
        let number = |k: &str| action[k].as_u64().unwrap_or(0);
        match action["do"].as_str().unwrap_or_default() {
            "state" => {
                if !self.download.running.load(Ordering::SeqCst) && self.unfinished().exists() {
                    if let Err(e) = self.download() {
                        eprintln!("translate: the download does not go on: {e}");
                    }
                }
            }
            "set" => {
                let mut c = self.chosen()?;
                if let Ok(l) = serde_json::from_value(action["yours"].clone()) {
                    c.yours = l;
                }
                if let Some(b) = action["listenOnly"].as_bool() {
                    c.listen_only = b;
                }
                if let Some(n) = action["textSize"].as_u64() {
                    c.text_size = n.min(u64::from(TEXT_SIZES - 1)) as u8;
                }
                if let Some(b) = action["mobileData"].as_bool() {
                    c.mobile_data = b;
                }
                if let Some(b) = action["told"].as_bool() {
                    c.told = b;
                }
                if let Some(b) = action["speak"].as_bool() {
                    c.speak = b;
                }
                if let Some(b) = action["ownSpeaker"].as_bool() {
                    c.own_speaker = b;
                }
                if let Some(b) = action["faster"].as_bool() {
                    c.faster = b;
                }
                if let Some(b) = action["beside"].as_bool() {
                    c.beside = b;
                }
                if let Some(into) = action["into"].as_str().and_then(Tongue::of) {
                    c.into = into.code.into();
                }
                self.keep(&c)?;
                let paced = lock(&self.speech).pace(c.faster);
                for (id, speed) in paced {
                    self.host.voice().pace(id, speed);
                }
                if action.get("into").is_some() {
                    let text = zeroize::Zeroizing::new(lock(&self.typed).text().to_string());
                    if !text.is_empty() {
                        self.write(&text, None)?;
                    }
                }
                if action.get("speak").is_some() || action.get("ownSpeaker").is_some() {
                    self.hush();
                    if self.running() {
                        self.host.mic_start(c.speak, self.epoch.load(Ordering::SeqCst))?;
                    }
                }
            }
            "start" => self.start()?,
            "warm" => self.warm()?,
            "stop" => self.stop(),
            "again" => self.again(action["line"].as_u64().ok_or("no line")?)?,
            "phrase" => self.phrase(action["text"].as_str().ok_or("no text")?, action["lang"].as_str().and_then(Tongue::of).ok_or("no such language")?)?,
            // the screen closed on a finished talk: its words go; the models stay
            // for the next one while the screen is open
            "clear" if !self.running() => {
                self.hush();
                lock(&self.talk).clear(None);
                lock(&self.typed).clear();
            }
            "write" => self.write(action["text"].as_str().ok_or("no text")?, action["from"].as_str().and_then(Tongue::of))?,
            // a fixed phrase in place of line `of`
            "tell" if action["fixed"].is_string() && action["of"].is_u64() => self.instead(action["of"].as_u64().unwrap_or_default(), action["text"].as_str().ok_or("no text")?, action["fixed"].as_str().unwrap_or_default())?,
            "open" => self.open(action["with"].as_str().and_then(Tongue::of).ok_or("no such language")?)?,
            "tell" => self.tell(if action["side"] == "theirs" { talk::Side::Theirs } else { talk::Side::Yours }, action["text"].as_str().ok_or("no text")?, action["fixed"].as_str())?,
            // the screen was left: a talk goes on, an idle engine does not
            "leave" => {
                if !self.running() {
                    self.hush();
                    self.rest();
                }
            }
            "micSettings" => self.host.mic_settings(),
            "voiceSettings" => self.host.voice().settings(),
            "download" => self.download()?,
            "add" => self.add()?,
            "cancel" => self.download.cancel.store(true, Ordering::SeqCst),
            "delete" => self.delete()?,
            _ => return Err("not a translate action".into()),
        }
        Ok(self.state(number("talk"), number("rev")))
    }
}

/// The most characters typed into a talk at once: a sentence or two, or an
/// address, for the talk's own translations wait meanwhile
const TOLD: usize = 500;

/// Percent of the battery at which a talk says so: about half an hour of it
/// (docs/design/translator-app.md, A traveller's day)
const LOW: u8 = 10;

/// The most characters of a phrase said aloud
const PHRASE: usize = 200;

/// How often the device is asked for its memory while the models lie idle
const LOOK: Duration = Duration::from_secs(2);

fn code(lang: Lang) -> &'static str {
    <&Tongue>::from(lang).code
}

fn other(lang: Lang) -> Lang {
    match lang {
        Lang::En => Lang::Zh,
        Lang::Zh => Lang::En,
    }
}

/// The translator in the device's memory: gone with its sitting
#[derive(Default)]
struct Mine(Option<Arc<Translate>>);

impl OfSitting for Mine {
    const APP: &'static str = "translate";
}

/// The typed text's worker, which a lock may drop before its first step, its
/// thread there or not: then nobody is translating, and no word stays
struct Telling(Arc<Translate>);

impl Drop for Telling {
    fn drop(&mut self) {
        self.0.telling.fetch_sub(1, Ordering::SeqCst);
        self.0.let_go();
    }
}

struct Unbegun(Option<Arc<Translate>>);

impl Unbegun {
    fn begins(mut self) {
        self.0 = None;
    }
}

impl Drop for Unbegun {
    fn drop(&mut self) {
        if let Some(t) = self.0.take() {
            let mut typed = lock(&t.typed);
            typed.clear();
            typed.working = false;
        }
    }
}

// what still holds it, work of its own at its last step, finds it over
impl Drop for Mine {
    fn drop(&mut self) {
        if let Some(t) = self.0.take() {
            t.over();
        }
    }
}

/// This sitting's translator, made when it is first asked for; None once the
/// sitting is over
pub fn of(sitting: &Sitting, make: impl FnOnce() -> Arc<Translate>) -> Option<Arc<Translate>> {
    sitting.memory(|m: &mut Mine| m.0.get_or_insert_with(make).clone())
}

struct Translator;

impl Service for Translator {
    // nothing is held outside the device's memory
    fn forget(&self, _: &Device, _: u64) {}
}

/// The translator's name for the device's `behind`
pub fn register() {
    hooks::register("translate", &Translator);
}

#[cfg(target_os = "android")]
pub use selftest::run as phone_test;

/// The translator as this phone runs it
#[cfg(target_os = "android")]
pub fn phone(dir: PathBuf, device: &Device) -> Result<Arc<Translate>, String> {
    let sitting = device.this_sitting().ok_or("locked")?;
    of(&sitting, || mic::translator(dir, device.clone())).ok_or_else(|| "locked".into())
}

/// What a person calls a talk, as part of a file's name on every system
fn file_name(called: &str) -> String {
    let plain: String = called.chars().map(|c| if c.is_control() || r#"/\<>:"|?*"#.contains(c) { ' ' } else { c }).take(60).collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches('.').to_string()
}
