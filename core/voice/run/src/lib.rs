//! Running Dictation on this device (docs/design/dictation.md, How it fits
//! together): `start` opens the microphone and fills a locked, zeroed buffer;
//! `stop` closes the microphone at once, hands the audio to the engine, zeroes
//! it, and returns the text (a dictation) or the transcript (a meeting).
//! The microphone is opened only between the two, and no audio is written
//! anywhere. The models come from the store, hashed again before each load.
use commonty_ai_engine::{Ggml, Vad, VadParams};
use commonty_ai_runtime::backend::{Backend, Described, Done, Error as BackendError, Event, Flow, Job, LoadSpec};
use commonty_ai_runtime::store::Store;
use commonty_voice::audio::{AudioBuffer, MAX_SECONDS};
use commonty_voice::dictate::{self, Dictated};
use commonty_voice::meeting::{Meeting, Speech};
use commonty_voice::models::{self, Role};
use commonty_voice::settings::{Account, Device};
use commonty_voice::vocab::Vocabulary;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

pub mod listen;
pub mod worker;

/// A meeting may be recorded this long (two hours); a dictation, ten minutes.
pub const MEETING_SECONDS: usize = 2 * 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dictation,
    Meeting,
}

/// Where the audio goes, on the audio thread: quick, never blocking.
pub type Sink = Box<dyn FnMut(&[f32]) + Send>;

/// Something that is listening: dropping it stops and closes the microphone.
pub trait Capture: Send {
    fn level(&self) -> f32;
}

/// Where audio comes from: the app's microphone (a thread of the sitting, which
/// the lock ends), or a script in the tests.
pub trait Source: Send + Sync {
    fn open(&self, device: Option<&str>, sink: Sink) -> Result<Box<dyn Capture>, String>;
}

/// The loaded models.
pub struct Engines {
    pub ears: Arc<dyn Backend>,
    pub brain: Option<Arc<dyn Backend>>,
    pub vad: Option<Mutex<Vad>>,
    /// Starts loading in the background (the engine's process): what a recording's start does, so that the
    /// models are in by the time the person has finished speaking
    pub warm: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// Speech to text: Qwen3-ASR for the languages it has (all but what the person pinned that it lacks), and Whisper for those,
/// loaded the first time one is wanted and only if it was downloaded.
pub struct Ears {
    qwen: Ggml,
    dir: std::path::PathBuf,
    whisper: Mutex<Option<Arc<Ggml>>>,
}

impl Ears {
    /// Loads Qwen3-ASR (and its audio part) from the store, each file checked first: with a graphics card when the build has
    /// one and it works, on the processor if not.
    pub fn open(dir: &Path) -> Result<Ears, String> {
        let store = Store::new(dir).map_err(|e| e.to_string())?;
        let (model, projector) = models::ears_ready(&store).ok_or("Dictation's speech model is not downloaded yet")?;
        let qwen = Ggml::new();
        qwen.load(&spec(&models::wanted(Role::Ears).file.sha256, 0), &model, Some(&projector)).map_err(|e| e.to_string())?;
        Ok(Ears { qwen, dir: dir.to_path_buf(), whisper: Mutex::new(None) })
    }

    fn whisper(&self) -> Result<Arc<Ggml>, BackendError> {
        let mut w = self.whisper.lock().unwrap_or_else(|e| e.into_inner());
        if w.is_none() {
            let store = Store::new(&self.dir).map_err(|e| BackendError::Engine(e.to_string()))?;
            let path = models::ready(&store, Role::Whisper).ok_or_else(|| BackendError::Engine("The language you chose needs Whisper: download it in Dictation's settings. It is not downloaded yet".into()))?;
            let g = Ggml::new();
            g.load(&spec(&models::wanted(Role::Whisper).file.sha256, 0), &path, None)?;
            *w = Some(Arc::new(g));
        }
        Ok(w.as_ref().expect("just set").clone())
    }
}

impl Backend for Ears {
    fn describe(&self) -> Described {
        self.qwen.describe()
    }
    fn load(&self, _: &LoadSpec, _: &Path, _: Option<&Path>) -> Result<(), BackendError> {
        Ok(())
    }
    fn unload(&self) {
        self.qwen.unload();
        *self.whisper.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, BackendError> {
        match job {
            Job::Transcribe { languages, .. } if models::needs_whisper(languages) => self.whisper()?.run(job, out),
            _ => self.qwen.run(job, out),
        }
    }
    fn clear(&self, _: u32) -> Result<(), BackendError> {
        Ok(())
    }
}

/// The two models as one backend: recognition goes to the speech model, chat to the clean-up model.
/// This is what runs in the worker process. The speech model is there first; the clean-up model loads
/// behind it, and a chat request waits for it, so that hearing never waits for clean-up to load.
pub struct Pair {
    pub ears: Ears,
    brain: Mutex<Brain>,
    loaded: std::sync::Condvar,
}

enum Brain {
    Loading,
    Ready(Option<Arc<Ggml>>),
}

impl Pair {
    /// `brain` loads on its own thread (nothing: no clean-up model here); the speech model is already in.
    pub fn new(ears: Ears, load_brain: impl FnOnce() -> Option<Ggml> + Send + 'static) -> Arc<Pair> {
        let pair = Arc::new(Pair { ears, brain: Mutex::new(Brain::Loading), loaded: std::sync::Condvar::new() });
        let p = pair.clone();
        // ends when the model is in; the worker process is ended by its owner, and this with it
        std::thread::spawn(move || {
            let b = load_brain().map(Arc::new);
            *p.brain.lock().unwrap_or_else(|e| e.into_inner()) = Brain::Ready(b);
            p.loaded.notify_all();
        });
        pair
    }

    fn brain(&self) -> Option<Arc<Ggml>> {
        let mut g = self.brain.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match &*g {
                Brain::Ready(b) => return b.clone(),
                Brain::Loading => g = self.loaded.wait(g).unwrap_or_else(|e| e.into_inner()),
            }
        }
    }
}

impl Backend for Pair {
    fn describe(&self) -> Described {
        self.ears.describe()
    }
    fn load(&self, _: &LoadSpec, _: &Path, _: Option<&Path>) -> Result<(), BackendError> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, BackendError> {
        match job {
            Job::Transcribe { .. } => self.ears.run(job, out),
            _ => self.brain().ok_or(BackendError::NotLoaded)?.run(job, out),
        }
    }
    fn clear(&self, _: u32) -> Result<(), BackendError> {
        Ok(())
    }
}

/// What the worker process does when the app starts it: load the models of `init` and serve on standard input and output.
pub fn serve_worker() -> i32 {
    worker::serve(std::io::stdin().lock(), std::io::stdout().lock(), |init| {
        let ears = Ears::open(Path::new(&init.dir))?;
        let (want_brain, dir) = (init.brain, init.dir.clone());
        Ok(Pair::new(ears, move || {
            if !want_brain {
                return None;
            }
            let store = Store::new(Path::new(&dir)).ok()?;
            let p = models::ready(&store, Role::Brain)?;
            let b = Ggml::new();
            b.load(&spec(&models::wanted(Role::Brain).file.sha256, 4096), &p, None).ok()?;
            Some(b)
        }) as Arc<dyn Backend>)
    })
}

impl Engines {
    /// Loads what the store holds, each file hashed again first. The speech
    /// model is needed; the clean-up model and the VAD are used if present.
    pub fn from_store(dir: &Path, load_brain: bool) -> Result<Engines, String> {
        commonty_ai_engine::cpu_supported()?;
        let store = Store::new(dir).map_err(|e| e.to_string())?;
        let ears = Ears::open(dir)?;
        let brain = if load_brain {
            models::ready(&store, Role::Brain).and_then(|p| {
                let b = Ggml::new();
                b.load(&spec(&models::wanted(Role::Brain).file.sha256, 4096), &p, None).ok()?;
                Some(b)
            })
        } else {
            None
        };
        let vad = models::ready(&store, Role::Voice).and_then(|p| Vad::open(&p, 2).ok()).map(Mutex::new);
        Ok(Engines { ears: Arc::new(ears), brain: brain.map(|b| Arc::new(b) as Arc<dyn Backend>), vad, warm: None })
    }

    /// The same models in a process of their own (`worker`): `command` starts it (the app itself,
    /// with its worker flag). Nothing is loaded here but the voice detection; the worker loads the
    /// rest, hashing each file again first, when it is first asked.
    pub fn supervised(dir: &Path, load_brain: bool, command: Arc<dyn Fn() -> Command + Send + Sync>) -> Result<Engines, String> {
        commonty_ai_engine::cpu_supported()?;
        let store = Store::new(dir).map_err(|e| e.to_string())?;
        if models::files(Role::Ears).iter().any(|w| store.path(&w.file).is_none()) {
            return Err("Dictation's speech model is not downloaded yet".into());
        }
        let brain_here = load_brain && store.path(&models::wanted(Role::Brain).file).is_some();
        let worker = Arc::new(worker::Worker::new(command, worker::Init { dir: dir.to_string_lossy().into_owned(), brain: brain_here }));
        let vad = models::ready(&store, Role::Voice).and_then(|p| Vad::open(&p, 2).ok()).map(Mutex::new);
        let warm = worker.clone();
        Ok(Engines { ears: worker.clone(), brain: brain_here.then_some(worker as Arc<dyn Backend>), vad, warm: Some(Arc::new(move || warm.warm())) })
    }
}

fn spec(sha: &str, context: u32) -> LoadSpec {
    LoadSpec { sha256: sha.into(), context, slots: 1, gpu_layers: None, cpu_moe: 0, threads: 0 }
}

/// Where the speech is: the VAD's answer, or (no VAD downloaded yet) the whole
/// recording, which the windows then cut.
fn speech_of(engines: &Engines, pcm: &[f32]) -> Result<Vec<Speech>, String> {
    Ok(match &engines.vad {
        Some(v) => v
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .speech(pcm, VadParams::default())
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|s| Speech { start: s.start, end: s.end })
            .collect(),
        None => vec![Speech { start: 0.0, end: pcm.len() as f32 / dictate::RATE as f32 }],
    })
}

/// What a finished recording needs to know.
pub struct Context<'a> {
    pub account: &'a Account,
    pub device: &'a Device,
    pub vocab: &'a Vocabulary,
    pub device_name: &'a str,
    /// the receiving app's name, for a dictation
    pub app: Option<&'a str>,
    pub id: &'a str,
    pub title: &'a str,
    pub now: u64,
    /// the person's own notes in a meeting, with their times
    pub notes: &'a [(f32, String)],
}

pub enum Finished {
    Dictation(Box<Dictated>),
    Meeting(Meeting),
}

struct Active {
    kind: Kind,
    buf: Arc<Mutex<AudioBuffer>>,
    capture: Box<dyn Capture>,
    started: std::time::Instant,
    /// ends the hearing thread (a dictation's words while it is spoken)
    over: Arc<std::sync::atomic::AtomicBool>,
    /// the streaming recogniser's end of the recording: it gives back the model and the whole text (`stream`)
    stream: Option<std::sync::mpsc::Receiver<StreamEnd>>,
    /// this recording was heard to be in a language the streaming recogniser does not know (`hear_meanwhile`)
    foreign: Arc<std::sync::atomic::AtomicBool>,
    sofar: Arc<Sofar>,
    telling: Arc<Mutex<Telling>>,
}

/// What the streaming recogniser hands back when the recording is over
struct StreamEnd {
    listener: listen::Listener,
    text: Result<String, String>,
}

/// The streaming recogniser, loaded once (a dozen seconds) and kept between dictations
enum Slot {
    Empty,
    Loading,
    Ready(listen::Listener),
}

/// How long the end of a recording waits for the streaming recogniser to give its last words: it has a tenth of a second of
/// sound left to hear and what it held back, about a quarter of a second of work. Past this it is given up for the sentence
/// (the heavier recogniser does it, as when there is none), and loaded again for the next.
const STREAM_END_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// The languages the streaming recogniser knows (English and Chinese): for any other the heavier one hears the sentence
fn streams(languages: &[String]) -> bool {
    languages.iter().all(|l| streamed_language(l))
}
fn streamed_language(l: &str) -> bool {
    matches!(l.split(['-', '_']).next().unwrap_or(""), "en" | "zh")
}
/// How much of a dictation the heavier recogniser hears to tell its language, when the person has set none: with less it takes some
/// Spanish and French for Chinese (docs/design/dictation.md)
const LANGUAGE_SOUND: usize = 16_000 * 7 / 2;

/// How often the words so far are asked for while a dictation is spoken, and the pass that is too slow for it: a computer
/// that takes longer than this for one pass of what has been said does not show words while they are spoken (it would keep the
/// engine from the sentence's own end), and says so by showing none.
const HEAR_EVERY: std::time::Duration = std::time::Duration::from_millis(1000);
const HEAR_PASS_MOST: std::time::Duration = std::time::Duration::from_millis(2500);
/// Nothing is asked for before this much has been said, and no more than the last window is looked at
const HEAR_LEAST: usize = 16_000 * 3 / 2;
const HEAR_WINDOW: usize = 16_000 * 28;

/// The recogniser's word for the language of a stretch of sound; None: nothing is said in it. The sound is gone after.
fn ask_language(ears: &dyn Backend, pcm: Vec<f32>) -> Result<Option<String>, BackendError> {
    let job = Job::Transcribe { pcm, languages: Vec::new(), context: Vec::new(), so_far: false, tell: true };
    let mut told = None;
    let ran = ears.run(&job, &mut |e| {
        if let Event::Segment { lang, .. } = e {
            told = lang.filter(|l| !l.is_empty());
        }
        Flow::Go
    });
    if let Job::Transcribe { mut pcm, .. } = job {
        pcm.iter_mut().for_each(|s| *s = 0.0);
    }
    ran.map(|_| told)
}

/// The language of a recording while it is spoken, as far as it is known. Held while the recogniser is asked, so that the recording's
/// end waits for an answer on its way instead of asking again.
#[derive(Default)]
struct Telling {
    /// from enough sound to believe it, whatever comes after
    sure: bool,
    /// what the sound up to `heard` samples was taken for
    lang: Option<String>,
    heard: usize,
}

/// When a sentence shorter than LANGUAGE_SOUND may end, it is asked about these much of it
const LANGUAGE_EARLY: [usize; 2] = [16_000 * 3 / 2, 16_000 * 5 / 2];
/// An answer about all but this much of a sentence is about the sentence
const LANGUAGE_LATE: usize = 16_000 * 7 / 10;
/// A computer that takes longer than this for the question is not asked it while the person waits for the text
const LANGUAGE_WAIT: std::time::Duration = std::time::Duration::from_millis(1200);

/// The language of a recording, from the first stretch of it with words in; None when it ended before, or the engine failed.
/// `telling`: also what shorter stretches seemed to be, for a recording that ends before that. `took`: how long the last question was.
fn tell_language(engines: &Mutex<Option<Arc<Engines>>>, buf: &Mutex<AudioBuffer>, over: &std::sync::atomic::AtomicBool, telling: &Mutex<Telling>, took: &Mutex<Option<std::time::Duration>>) -> Option<String> {
    let mut early = LANGUAGE_EARLY.iter();
    let mut next = early.next();
    let mut from = 0;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(50));
        let Some(engine) = engines.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
            if over.load(std::sync::atomic::Ordering::Relaxed) {
                return None;
            }
            continue;
        };
        let mut t = telling.lock().unwrap_or_else(|e| e.into_inner());
        // looked at with `telling` in hand: a recording that is over is asked about by its end alone
        if over.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        let to = next.copied().unwrap_or(from + LANGUAGE_SOUND);
        let pcm = {
            let b = buf.lock().unwrap_or_else(|e| e.into_inner());
            // a computer that took its time over an early question may have the sound for the last one already
            let to = if b.samples().len() >= from + LANGUAGE_SOUND { from + LANGUAGE_SOUND } else { to };
            let Some(stretch) = b.samples().get(from..to) else { continue };
            if to == from + LANGUAGE_SOUND {
                next = None;
            }
            stretch.to_vec()
        };
        let heard = from + pcm.len();
        let began = std::time::Instant::now();
        let told = ask_language(engine.ears.as_ref(), pcm).ok()?;
        *took.lock().unwrap_or_else(|e| e.into_inner()) = Some(began.elapsed());
        *t = Telling { sure: next.is_none() && told.is_some(), lang: told, heard };
        if next.is_some() {
            next = early.next();
        } else if t.sure {
            return t.lang.clone();
        } else {
            // nothing was said yet: the sound after it tells
            from += LANGUAGE_SOUND / 2;
        }
    }
}

/// What the engine keeps of a recording between the passes over it (`so_far`) is gone when the recording is: held by the recording and
/// by the thread that asks, and the last of them to let go tells the engine, however the recording ended.
struct Sofar {
    engines: Arc<Mutex<Option<Arc<Engines>>>>,
    asked: std::sync::atomic::AtomicBool,
}

impl Drop for Sofar {
    fn drop(&mut self) {
        if !*self.asked.get_mut() {
            return;
        }
        // (none at a lock: the engine is gone, and what it kept with it)
        let engine = self.engines.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(e) = engine {
            // no sound, and none to come
            let _ = e.ears.run(&Job::Transcribe { pcm: Vec::new(), languages: Vec::new(), context: Vec::new(), so_far: false, tell: false }, &mut |_| Flow::Go);
        }
    }
}

/// Where the models are and how to start the process that holds them.
type Supervision = (std::path::PathBuf, Arc<dyn Fn() -> Command + Send + Sync>);

pub struct Recorder {
    source: Arc<dyn Source>,
    engines: Arc<Mutex<Option<Arc<Engines>>>>,
    active: Mutex<Option<Active>>,
    // recognition on another of the member's devices, for a dictation when this one has no speech model
    helper: Mutex<Option<Arc<dyn Backend>>>,
    // how to start the engine's own process (`worker`); none: the models are loaded in this process
    command: Mutex<Option<Supervision>>,
    // a recording the engine did not answer for, in memory only, for one more try (`retry`)
    kept: Mutex<Option<(Kind, Vec<f32>)>>,
    // the words of a dictation so far, while it is spoken (zeroed when it ends), and what to expect of it
    heard: Arc<Mutex<String>>,
    // the streaming recogniser: its four files, the library, and the model once loaded
    listen_files: Mutex<Option<([std::path::PathBuf; 4], Option<std::path::PathBuf>)>>,
    listener: Arc<Mutex<Slot>>,
    // the last dictation's sound, held in memory for the heavier recogniser's second look and zeroed after it
    second: Mutex<Option<Vec<f32>>>,
    hint: Mutex<(Vec<String>, Vec<String>)>,
    // the language the heavier recogniser last heard here, in memory only: what to expect of the next dictation when none is set
    spoken: Arc<Mutex<Option<String>>>,
    /// how long the last question for the language took
    told_in: Arc<Mutex<Option<std::time::Duration>>>,
}

/// The lock drops the recorder: a recording in the air ends with it. Without this the threads that listen to it would never hear that
/// it is over, and would keep its sound and the engine after the lock.
impl Drop for Recorder {
    fn drop(&mut self) {
        // the engine first, so that nothing more is asked of it (while it still loads nothing was)
        if let Ok(mut e) = self.engines.try_lock() {
            *e = None;
        }
        if let Some(a) = self.active.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            drop(a.capture);
            a.over.store(true, std::sync::atomic::Ordering::Relaxed);
            a.buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        if let Some((_, mut pcm)) = self.kept.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            pcm.iter_mut().for_each(|s| *s = 0.0);
        }
        self.forget_second();
        self.heard.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

impl Recorder {
    pub fn new(source: Arc<dyn Source>) -> Recorder {
        Recorder { source, engines: Arc::new(Mutex::new(None)), active: Mutex::new(None), helper: Mutex::new(None), command: Mutex::new(None), kept: Mutex::new(None), heard: Arc::new(Mutex::new(String::new())), listen_files: Mutex::new(None), listener: Arc::new(Mutex::new(Slot::Empty)), second: Mutex::new(None), hint: Mutex::new((Vec::new(), Vec::new())), spoken: Arc::new(Mutex::new(None)), told_in: Arc::new(Mutex::new(None)) }
    }

    /// Engines already loaded (the tests', or kept from a first run).
    pub fn with_engines(source: Arc<dyn Source>, engines: Engines) -> Recorder {
        Recorder { source, engines: Arc::new(Mutex::new(Some(Arc::new(engines)))), active: Mutex::new(None), helper: Mutex::new(None), command: Mutex::new(None), kept: Mutex::new(None), heard: Arc::new(Mutex::new(String::new())), listen_files: Mutex::new(None), listener: Arc::new(Mutex::new(Slot::Empty)), second: Mutex::new(None), hint: Mutex::new((Vec::new(), Vec::new())), spoken: Arc::new(Mutex::new(None)), told_in: Arc::new(Mutex::new(None)) }
    }

    /// Runs the models in a process of their own, started with `command` (the app itself with its worker
    /// flag): one that does not answer is ended by its process id and started again with the same audio.
    /// A recording's start begins loading the models in `dir`, so that they are in when it ends.
    pub fn supervise(&self, dir: &Path, command: Arc<dyn Fn() -> Command + Send + Sync>) {
        *self.command.lock().unwrap_or_else(|e| e.into_inner()) = Some((dir.to_path_buf(), command));
    }

    // the models start loading as the person starts to speak (supervised engines only)
    fn warm(&self, kind: Kind) {
        let Some((dir, _)) = self.command.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        if let Ok(e) = self.engines(&dir, kind) {
            if let Some(w) = &e.warm {
                w();
            }
        }
    }

    /// Words while the person speaks: the streaming recogniser's four files (checked by the caller) and, for a test, the library.
    /// It is loaded now, behind this call (a dozen seconds, once), so that the first dictation has it; a computer without the
    /// library, or whose model does not open, dictates without it.
    pub fn hear_with(&self, files: [std::path::PathBuf; 4], library: Option<std::path::PathBuf>) {
        *self.listen_files.lock().unwrap_or_else(|e| e.into_inner()) = Some((files, library));
        self.load_listener();
    }

    /// A recogniser already loaded (the tests').
    #[doc(hidden)]
    pub fn hear_with_listener(&self, l: listen::Listener) {
        *self.listener.lock().unwrap_or_else(|e| e.into_inner()) = Slot::Ready(l);
    }

    fn load_listener(&self) {
        let Some((files, library)) = self.listen_files.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        {
            let mut slot = self.listener.lock().unwrap_or_else(|e| e.into_inner());
            if !matches!(*slot, Slot::Empty) {
                return;
            }
            *slot = Slot::Loading;
        }
        let slot = self.listener.clone();
        // ends when the model is in (or has failed)
        std::thread::spawn(move || {
            let loaded = listen::Listener::open(&files, library.as_deref());
            let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
            *s = match loaded {
                Ok(l) => Slot::Ready(l),
                Err(e) => {
                    eprintln!("words while you speak: {e}");
                    Slot::Empty
                }
            };
        });
    }

    /// The heavier recogniser's second look at the last dictation, from the sound held for it, which is zeroed as it is done. The
    /// text it makes (None if it is not there, or hears nothing). Never waited for: run it behind, and let it only replace history.
    pub fn second_look(&self, dir: &Path, device: &Device, vocab: &Vocabulary) -> Option<String> {
        let mut pcm = self.second.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        let text = self.engines(dir, Kind::Dictation).ok().and_then(|e| {
            dictate::recognise(e.ears.as_ref(), &pcm, device, vocab).ok().map(|segs| {
                self.was_spoken(segs.iter().find_map(|s| s.lang.as_deref()));
                segs.iter().map(|s| s.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ")
            })
        });
        pcm.iter_mut().for_each(|s| *s = 0.0);
        text.filter(|t| !t.is_empty())
    }

    /// What the heavier recogniser's second look (`second_look`) makes of the dictation, cleaned if the clean-up model is there and wanted:
    /// the text that replaces the history entry, if it is another than was typed.
    pub fn second_text(&self, dir: &Path, t: &dictate::Tidy, better: &str) -> Option<String> {
        let engines = self.engines(dir, Kind::Dictation).ok()?;
        t.second_look(better, engines.brain.as_deref())
    }

    /// Throws the sound kept for the second look away (the next recording does it too)
    pub fn forget_second(&self) {
        if let Some(mut p) = self.second.lock().unwrap_or_else(|e| e.into_inner()).take() {
            p.iter_mut().for_each(|s| *s = 0.0);
        }
    }

    /// The languages the person speaks and the words to expect, for the words shown while a dictation is spoken (the recording's own
    /// final pass is given them by its `Context`).
    pub fn hint(&self, languages: Vec<String>, context: Vec<String>) {
        *self.hint.lock().unwrap_or_else(|e| e.into_inner()) = (languages, context);
    }

    /// The words of the dictation so far, as the engine heard them a moment ago; empty when nothing is being said, when the engine is
    /// not up yet, or when this computer is too slow to hear while it is spoken.
    pub fn heard(&self) -> String {
        self.heard.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    // The streaming recogniser, if it is loaded and the person's languages are its own: a thread feeds it the sound as it comes, a
    // tenth of a second at a time, and the words are shown as they are written. When the recording is over the thread gives the
    // model back with the whole text (`StreamEnd`). Never more than the recogniser's own work: nothing waits for it but the end.
    // With no language set it is not used while the last thing heard here was in a language it does not know, and what it writes is
    // shown until this recording is heard to be in one (`foreign`).
    fn stream(&self, buf: Arc<Mutex<AudioBuffer>>, over: Arc<std::sync::atomic::AtomicBool>, foreign: Arc<std::sync::atomic::AtomicBool>) -> Option<std::sync::mpsc::Receiver<StreamEnd>> {
        let set = self.hint.lock().unwrap_or_else(|e| e.into_inner()).0.clone();
        if !streams(&set) || (set.is_empty() && self.spoken.lock().unwrap_or_else(|e| e.into_inner()).as_deref().is_some_and(|l| !streamed_language(l))) {
            return None;
        }
        let mut listener = {
            let mut slot = self.listener.lock().unwrap_or_else(|e| e.into_inner());
            match std::mem::replace(&mut *slot, Slot::Empty) {
                Slot::Ready(l) => l,
                other => {
                    *slot = other;
                    drop(slot);
                    self.load_listener();
                    return None;
                }
            }
        };
        let heard = self.heard.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        // ends when the recording does: it sends the model back, and is gone
        std::thread::spawn(move || {
            use std::sync::atomic::Ordering::Relaxed;
            let (mut fed, mut text) = (0usize, String::new());
            let mut failed = None;
            let mut feed = |listener: &mut listen::Listener, text: &mut String, last: bool| -> Result<(), String> {
                loop {
                    let chunk: Vec<f32> = {
                        let b = buf.lock().unwrap_or_else(|e| e.into_inner());
                        let all = b.samples();
                        if fed >= all.len() {
                            Vec::new()
                        } else {
                            let to = (fed + 1600 * 4).min(all.len());
                            all[fed..to].to_vec()
                        }
                    };
                    if chunk.is_empty() {
                        break;
                    }
                    fed += chunk.len();
                    let mut chunk = chunk;
                    let new = listener.hear(&chunk);
                    chunk.iter_mut().for_each(|s| *s = 0.0);
                    text.push_str(&new?);
                    {
                        let mut shown = heard.lock().unwrap_or_else(|e| e.into_inner());
                        if !foreign.load(Relaxed) {
                            *shown = text.trim().to_string();
                        }
                    }
                    if !last && over.load(Relaxed) {
                        break;
                    }
                }
                Ok(())
            };
            while !over.load(Relaxed) && failed.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(50));
                // not its language: it rests, and the processor is the other one's
                if foreign.load(Relaxed) {
                    continue;
                }
                if let Err(e) = feed(&mut listener, &mut text, false) {
                    failed = Some(e);
                }
            }
            let result = match failed {
                Some(e) => Err(e),
                None if foreign.load(Relaxed) => listener.finish().map(|_| String::new()),
                None => feed(&mut listener, &mut text, true).and_then(|()| listener.finish().map(|t| text.push_str(&t))).map(|()| text.trim().to_string()),
            };
            let _ = tx.send(StreamEnd { listener, text: result });
        });
        Some(rx)
    }

    // Whether a recording that ended before its language was sure is in one the streaming recogniser does not know: what it was last
    // taken for, if that was nearly all of it, or asked now.
    fn short_and_foreign(&self, telling: &Mutex<Telling>, pcm: &[f32]) -> bool {
        let t = telling.lock().unwrap_or_else(|e| e.into_inner());
        if t.sure {
            return false; // `foreign` says it
        }
        let told = if pcm.len() <= t.heard + LANGUAGE_LATE {
            t.lang.clone()
        } else {
            if self.told_in.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t > LANGUAGE_WAIT) {
                return false;
            }
            // (not waited for while it loads)
            let Some(engine) = self.engines.try_lock().ok().and_then(|e| e.clone()) else { return false };
            let began = std::time::Instant::now();
            let told = ask_language(engine.ears.as_ref(), pcm[pcm.len().saturating_sub(LANGUAGE_SOUND)..].to_vec()).ok().flatten();
            *self.told_in.lock().unwrap_or_else(|e| e.into_inner()) = Some(began.elapsed());
            told
        };
        told.is_some_and(|l| !streamed_language(&l))
    }

    fn was_spoken(&self, lang: Option<&str>) {
        if let Some(l) = lang.filter(|l| !l.is_empty()) {
            *self.spoken.lock().unwrap_or_else(|e| e.into_inner()) = Some(l.to_string());
        }
    }

    // A thread that asks the engine, once a second, for the words of the last stretch said: they appear while the person speaks,
    // and the sentence's end has only the last second to add. It stops with the recording, and for good when one pass takes longer
    // than HEAR_PASS_MOST (then the engine is kept for the sentence itself).
    // `foreign`: the streaming recogniser is at work and no language is set. It would write English-sounding words for any other, so this
    // one first tells the language (`tell_language`), and goes on only when it is not the streaming one's.
    fn hear_meanwhile(&self, buf: Arc<Mutex<AudioBuffer>>, over: Arc<std::sync::atomic::AtomicBool>, foreign: Option<Arc<std::sync::atomic::AtomicBool>>, sofar: Arc<Sofar>, telling: Arc<Mutex<Telling>>) {
        let (spoken, took) = (self.spoken.clone(), self.told_in.clone());
        let (engines, heard, hint) = (self.engines.clone(), self.heard.clone(), self.hint.lock().unwrap_or_else(|e| e.into_inner()).clone());
        // ends with the recording (`over`)
        std::thread::spawn(move || {
            use std::sync::atomic::Ordering::Relaxed;
            if let Some(foreign) = foreign {
                let Some(l) = tell_language(&engines, &buf, &over, &telling, &took) else { return };
                let theirs = streamed_language(&l);
                *spoken.lock().unwrap_or_else(|e| e.into_inner()) = Some(l);
                if theirs {
                    return;
                }
                let mut shown = heard.lock().unwrap_or_else(|e| e.into_inner());
                foreign.store(true, Relaxed);
                // after the end the words shown may be the next recording's
                if !over.load(Relaxed) {
                    shown.clear();
                }
            }
            let mut next = std::time::Instant::now() + HEAR_EVERY;
            while !over.load(Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(50));
                if std::time::Instant::now() < next {
                    continue;
                }
                let Some(engine) = engines.lock().unwrap_or_else(|e| e.into_inner()).clone() else { continue };
                let mut pcm: Vec<f32> = {
                    let b = buf.lock().unwrap_or_else(|e| e.into_inner());
                    let all = b.samples();
                    all[all.len().saturating_sub(HEAR_WINDOW)..].to_vec()
                };
                if pcm.len() < HEAR_LEAST {
                    next = std::time::Instant::now() + HEAR_EVERY;
                    continue;
                }
                let started = std::time::Instant::now();
                let mut text = String::new();
                let job = Job::Transcribe { pcm: std::mem::take(&mut pcm), languages: hint.0.clone(), context: hint.1.clone(), so_far: true, tell: false };
                sofar.asked.store(true, Relaxed);
                let ran = engine.ears.run(&job, &mut |e| {
                    if let Event::Segment { text: t, .. } = e {
                        text.push_str(t.trim());
                        text.push(' ');
                    }
                    Flow::Go
                });
                // the samples are the person's: gone as soon as the model has had them
                if let Job::Transcribe { mut pcm, .. } = job {
                    pcm.iter_mut().for_each(|s| *s = 0.0);
                }
                let took = started.elapsed();
                if over.load(Relaxed) || ran.is_err() || took > HEAR_PASS_MOST {
                    return;
                }
                *heard.lock().unwrap_or_else(|e| e.into_inner()) = text.trim().to_string();
                // at most half of the time is spent on it, so that a sentence's end seldom finds one under way
                next = std::time::Instant::now() + HEAR_EVERY.max(took);
            }
        });
    }

    /// Whether a recording is kept for `retry`.
    pub fn has_kept(&self) -> bool {
        self.kept.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// One more try with the recording the engine did not answer for.
    pub fn retry(&self, dir: &Path, ctx: &Context) -> Result<Finished, String> {
        let (kind, mut pcm) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or("There is no recording to try again")?;
        let result = self.finish(kind, &pcm, dir, ctx);
        self.settle(kind, &mut pcm, &result);
        result
    }

    // zeroes the audio, unless the engine did not answer: then it is kept in memory for `retry`
    fn settle(&self, kind: Kind, pcm: &mut Vec<f32>, result: &Result<Finished, String>) {
        if matches!(result, Err(e) if e.contains(worker::NOT_ANSWERING)) {
            *self.kept.lock().unwrap_or_else(|e| e.into_inner()) = Some((kind, std::mem::take(pcm)));
        } else {
            pcm.iter_mut().for_each(|s| *s = 0.0);
        }
    }

    /// A helper that recognises a dictation when this device cannot (its speech model is not here).
    /// Its text is typed as heard: the clean-up model is on this device or not at all.
    pub fn use_helper(&self, helper: Arc<dyn Backend>) {
        *self.helper.lock().unwrap_or_else(|e| e.into_inner()) = Some(helper);
    }

    pub fn recording(&self) -> Option<(Kind, f32)> {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|a| (a.kind, a.started.elapsed().as_secs_f32()))
    }

    pub fn level(&self) -> f32 {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0.0, |a| a.capture.level())
    }

    /// Opens the microphone. One recording at a time.
    pub fn start(&self, kind: Kind, microphone: Option<&str>) -> Result<(), String> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if active.is_some() {
            return Err("Already recording".into());
        }
        // a new recording replaces the one kept for another try
        if let Some((_, mut old)) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).take() {
            old.iter_mut().for_each(|s| *s = 0.0);
        }
        let seconds = if kind == Kind::Meeting { MEETING_SECONDS } else { MAX_SECONDS };
        let buf = Arc::new(Mutex::new(AudioBuffer::new(seconds)));
        let sink_buf = buf.clone();
        let capture = self.source.open(microphone, Box::new(move |s| {
            sink_buf.lock().unwrap_or_else(|e| e.into_inner()).push(s);
        }))?;
        let over = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.heard.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.forget_second();
        let foreign = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let sofar = Arc::new(Sofar { engines: self.engines.clone(), asked: false.into() });
        let telling = Arc::new(Mutex::new(Telling::default()));
        let mut stream = None;
        if kind == Kind::Dictation {
            stream = self.stream(buf.clone(), over.clone(), foreign.clone());
            if stream.is_none() {
                self.hear_meanwhile(buf.clone(), over.clone(), None, sofar.clone(), telling.clone());
            } else if self.hint.lock().unwrap_or_else(|e| e.into_inner()).0.is_empty() {
                self.hear_meanwhile(buf.clone(), over.clone(), Some(foreign.clone()), sofar.clone(), telling.clone());
            }
        }
        *active = Some(Active { kind, buf, capture, started: std::time::Instant::now(), over, stream, foreign, sofar, telling });
        drop(active);
        self.warm(kind);
        Ok(())
    }

    /// Stops listening and recognises what was heard. The microphone is
    /// closed before anything else happens, and the audio is zeroed after.
    pub fn stop(&self, dir: &Path, ctx: &Context) -> Result<Finished, String> {
        let a = self.active.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or("Not recording")?;
        // (`sofar` until the text is there)
        let Active { kind, buf, capture, over, stream, foreign, telling, sofar: _sofar, .. } = a;
        // the microphone first, so that the last sound is in the buffer before the streaming recogniser is told it is over
        drop(capture);
        over.store(true, std::sync::atomic::Ordering::Relaxed);
        let streamed = stream.and_then(|rx| self.streamed(rx));
        self.heard.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let pcm: Vec<f32> = buf.lock().unwrap_or_else(|e| e.into_inner()).samples().to_vec();
        // the words were heard while they were spoken: the text is ready now. The heavier recogniser's second look at the sound
        // (kept in memory until it has run) and the clean-up model come after, behind, and only replace history.
        // Not when the words are of a language the streaming one does not know, nor when none is set and none was heard here yet (a first
        // sentence too short to tell): the heavier one hears those now, if this device has it.
        let told = !ctx.device.languages.is_empty() || self.spoken.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        let theirs = !foreign.load(std::sync::atomic::Ordering::Relaxed) && (told || self.engines(dir, kind).is_err());
        // a sentence too short for that, with no language set, may be in another one than the sentence before it
        let theirs = theirs && !(streamed.is_some() && ctx.device.languages.is_empty() && self.short_and_foreign(&telling, &pcm));
        if let Some(text) = streamed.filter(|t| theirs && !t.trim().is_empty()) {
            let d = dictate::dictate_streamed(&text, ctx.account.clean_up, ctx.app, ctx.account, ctx.device, ctx.vocab, ctx.device_name, ctx.id, ctx.now);
            buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
            return match d {
                Ok(d) => {
                    *self.second.lock().unwrap_or_else(|e| e.into_inner()) = Some(pcm);
                    Ok(Finished::Dictation(Box::new(d)))
                }
                Err(e) => {
                    let mut pcm = pcm;
                    pcm.iter_mut().for_each(|s| *s = 0.0);
                    Err(e.to_string())
                }
            };
        }
        let result = self.finish(kind, &pcm, dir, ctx);
        buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let mut pcm = pcm;
        self.settle(kind, &mut pcm, &result);
        result
    }

    /// A decoded file's transcript (a recording in Files, or a film's sound):
    /// the VAD finds the speech, each window is recognised. Never touches the
    /// microphone, and needs only the speech model.
    pub fn transcribe(&self, dir: &Path, pcm: &[f32], device: &Device, vocab: &Vocabulary, still: &dyn Fn() -> bool) -> Result<commonty_voice::recording::Transcribed, String> {
        let engines = self.engines(dir, Kind::Meeting)?;
        let speech = speech_of(&engines, pcm)?;
        commonty_voice::recording::transcribe(engines.ears.as_ref(), pcm, &speech, device, vocab, still).map_err(|e| e.to_string())
    }

    /// The clean-up model's turn on a dictation already typed: what it makes of it, if the guard passes it and it differs.
    /// Never waited for by the typing: run it behind.
    pub fn tidy(&self, dir: &Path, t: &dictate::Tidy) -> Option<String> {
        let engines = self.engines(dir, Kind::Dictation).ok()?;
        t.run(engines.brain.as_deref()?)
    }

    // The streaming recogniser's last words and the model back in its place, waiting a little for it (`STREAM_END_WAIT`): the whole
    // text, or none when it failed or took too long (the heavier recogniser then hears the sentence, as when there is none).
    fn streamed(&self, rx: std::sync::mpsc::Receiver<StreamEnd>) -> Option<String> {
        match rx.recv_timeout(STREAM_END_WAIT) {
            Ok(end) => {
                let text = end.text.clone();
                // a model that failed is not kept: it is loaded again for the next dictation
                if text.is_ok() {
                    *self.listener.lock().unwrap_or_else(|e| e.into_inner()) = Slot::Ready(end.listener);
                } else {
                    drop(end.listener);
                    self.load_listener();
                }
                text.ok()
            }
            Err(_) => {
                self.load_listener();
                None
            }
        }
    }

    /// Throws the recording away.
    pub fn cancel(&self) {
        if let Some((_, mut pcm)) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).take() {
            pcm.iter_mut().for_each(|s| *s = 0.0);
        }
        self.forget_second();
        if let Some(a) = self.active.lock().unwrap_or_else(|e| e.into_inner()).take() {
            drop(a.capture);
            a.over.store(true, std::sync::atomic::Ordering::Relaxed);
            // the streaming recogniser gives its model back (and what it heard is dropped, zeroed with the buffer)
            if let Some(rx) = a.stream {
                let _ = self.streamed(rx);
            }
            self.heard.lock().unwrap_or_else(|e| e.into_inner()).clear();
            a.buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }

    fn engines(&self, dir: &Path, kind: Kind) -> Result<Arc<Engines>, String> {
        let mut e = self.engines.lock().unwrap_or_else(|e| e.into_inner());
        if e.is_none() {
            let command = self.command.lock().unwrap_or_else(|e| e.into_inner()).clone();
            *e = Some(Arc::new(match command {
                Some((_, c)) => Engines::supervised(dir, kind == Kind::Dictation, c)?,
                None => Engines::from_store(dir, kind == Kind::Dictation)?,
            }));
        }
        Ok(e.as_ref().expect("just set").clone())
    }

    fn finish(&self, kind: Kind, pcm: &[f32], dir: &Path, ctx: &Context) -> Result<Finished, String> {
        let engines = match self.engines(dir, kind) {
            Ok(e) => e,
            Err(e) => {
                let helper = self.helper.lock().unwrap_or_else(|e| e.into_inner()).clone();
                return match (kind, helper) {
                    (Kind::Dictation, Some(h)) => dictate::dictate(h.as_ref(), None, pcm, ctx.app, ctx.account, ctx.device, ctx.vocab, ctx.device_name, ctx.id, ctx.now)
                        .map(|d| Finished::Dictation(Box::new(d)))
                        .map_err(|e| e.to_string()),
                    _ => Err(e),
                };
            }
        };
        match kind {
            // the text at once; the clean-up model, if it has something to do, runs behind it (`Recorder::tidy`)
            Kind::Dictation => dictate::dictate_now(
                engines.ears.as_ref(),
                engines.brain.as_deref(),
                pcm,
                ctx.app,
                ctx.account,
                ctx.device,
                ctx.vocab,
                ctx.device_name,
                ctx.id,
                ctx.now,
            )
            .map(|d| {
                self.was_spoken(d.lang.as_deref());
                Finished::Dictation(Box::new(d))
            })
            .map_err(|e| e.to_string()),
            Kind::Meeting => {
                let speech = speech_of(&engines, pcm)?;
                dictate::meeting(engines.ears.as_ref(), pcm, &speech, ctx.notes, ctx.title, ctx.id, ctx.now, ctx.device, ctx.vocab)
                    .map(Finished::Meeting)
                    .map_err(|e| e.to_string())
            }
        }
    }
}
